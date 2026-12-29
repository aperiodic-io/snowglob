// The prepared app of soak.py: a small shop over HTTP with Postgres and Redis behind it.
package main

import (
	"bufio"
	"database/sql"
	"fmt"
	"log"
	"net"
	"net/http"
	"strconv"
	"strings"
	"sync"

	_ "github.com/lib/pq"
)

// One connection to Redis, enough of its protocol for commands with one answer.
type redis struct {
	sync.Mutex
	c net.Conn
	r *bufio.Reader
}

func (r *redis) do(args ...string) (string, error) {
	r.Lock()
	defer r.Unlock()
	if r.c == nil {
		c, err := net.Dial("tcp", "127.0.0.1:6379")
		if err != nil {
			return "", err
		}
		r.c, r.r = c, bufio.NewReader(c)
	}
	var b strings.Builder
	fmt.Fprintf(&b, "*%d\r\n", len(args))
	for _, a := range args {
		fmt.Fprintf(&b, "$%d\r\n%s\r\n", len(a), a)
	}
	s, err := "", error(nil)
	if _, err = r.c.Write([]byte(b.String())); err == nil {
		s, err = r.r.ReadString('\n')
	}
	if err != nil {
		r.c.Close()
		r.c = nil
		return "", err
	}
	s = strings.TrimSpace(s)
	if s[0] == '-' {
		return "", fmt.Errorf("redis: %s", s)
	}
	if s[0] != '$' {
		return s[1:], nil
	}
	n, _ := strconv.Atoi(s[1:])
	if n < 0 {
		return "", nil
	}
	v, err := r.r.ReadString('\n')
	return strings.TrimSpace(v), err
}

func main() {
	db, err := sql.Open("postgres", "host=127.0.0.1 user=postgres dbname=postgres sslmode=disable")
	if err != nil {
		log.Fatal(err)
	}
	db.SetMaxOpenConns(4)
	rd := &redis{}
	handle := func(path string, f func(q func(string) string) (string, error)) {
		http.HandleFunc(path, func(w http.ResponseWriter, r *http.Request) {
			s, err := f(r.URL.Query().Get)
			if err != nil {
				http.Error(w, err.Error(), 500)
				return
			}
			fmt.Fprintln(w, s)
		})
	}
	// Buys n of an item: stock and order in one transaction, a counter in Redis.
	handle("/buy", func(q func(string) string) (string, error) {
		tx, err := db.Begin()
		if err != nil {
			return "", err
		}
		defer tx.Rollback()
		var left int
		if err := tx.QueryRow("UPDATE items SET stock = stock - $1 WHERE id = $2 AND stock >= $1 RETURNING stock", q("n"), q("item")).Scan(&left); err == sql.ErrNoRows {
			return "sold out", nil
		} else if err != nil {
			return "", err
		}
		if _, err := tx.Exec("INSERT INTO orders(item, n, who) VALUES ($1, $2, $3)", q("item"), q("n"), q("who")); err != nil {
			return "", err
		}
		if err := tx.Commit(); err != nil {
			return "", err
		}
		sold, err := rd.do("INCRBY", "sold", q("n"))
		return fmt.Sprintf("left %d sold %s", left, sold), err
	})
	// Everything that a test may have changed, in one line.
	handle("/state", func(func(string) string) (string, error) {
		var orders, n, stock int
		var who string
		err := db.QueryRow("SELECT count(*), coalesce(sum(n), 0), coalesce(string_agg(DISTINCT who, ','), '-'), (SELECT sum(stock) FROM items) FROM orders").Scan(&orders, &n, &who, &stock)
		if err != nil {
			return "", err
		}
		sold, err := rd.do("GET", "sold")
		return fmt.Sprintf("orders %d n %d who %s stock %d sold %s", orders, n, who, stock, sold), err
	})
	log.Fatal(http.ListenAndServe(":8080", nil))
}
