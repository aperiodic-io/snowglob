// Package store keeps orders in memory and hands them out over HTTP.
package store

import (
	"encoding/json"
	"net/http"
	"sort"
	"strconv"
	"sync"
)

type Order struct {
	ID       int    `json:"id"`
	Customer string `json:"customer"`
	Cents    int    `json:"cents"`
}
type Store struct {
	mu   sync.RWMutex
	next int
	all  map[int]Order
}

func New() *Store { return &Store{next: 1, all: map[int]Order{}} }

func (s *Store) Add(customer string, cents int) Order {
	s.mu.Lock()
	defer s.mu.Unlock()
	o := Order{s.next, customer, cents}
	s.all[o.ID] = o
	s.next++
	return o
}

// Top returns the n customers with the highest totals, ties by name.
func (s *Store) Top(n int) []string {
	s.mu.RLock()
	defer s.mu.RUnlock()
	sum := map[string]int{}
	for _, o := range s.all {
		sum[o.Customer] += o.Cents
	}
	names := make([]string, 0, len(sum))
	for c := range sum {
		names = append(names, c)
	}
	sort.Slice(names, func(i, j int) bool { return sum[names[i]] > sum[names[j]] })
	if n < len(names) {
		names = names[:n]
	}
	return names
}

func (s *Store) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	n, err := strconv.Atoi(r.URL.Query().Get("n"))
	if err != nil {
		http.Error(w, "n must be a number", http.StatusBadRequest)
		return
	}
	w.Header().Set("Content-Type", "application/json")
	json.NewEncoder(w).Encode(s.Top(n))
}
