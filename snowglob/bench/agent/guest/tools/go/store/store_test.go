package store

import (
	"fmt"
	"io"
	"net/http/httptest"
	"reflect"
	"strings"
	"sync"
	"testing"
)

func TestTies(t *testing.T) {
	s := New()
	for i := 0; i < 26; i++ {
		s.Add(string(rune('z'-i)), 100)
	}
	if got := strings.Join(s.Top(26), ""); got != "abcdefghijklmnopqrstuvwxyz" {
		t.Fatal("ties are not sorted by name")
	}
}
func TestParallel(t *testing.T) {
	s := New()
	var wg sync.WaitGroup
	for g := 0; g < 8; g++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for i := 0; i < 5000; i++ {
				s.Add(fmt.Sprint("c", i%50), i)
			}
		}()
	}
	wg.Wait()
	if len(s.all) != 40000 {
		t.Fatal(len(s.all))
	}
}
func TestHTTP(t *testing.T) {
	s := New()
	s.Add("a", 5)
	s.Add("b", 7)
	srv := httptest.NewServer(s)
	defer srv.Close()
	for i := 0; i < 200; i++ {
		r, err := srv.Client().Get(srv.URL + "?n=2")
		if err != nil {
			t.Fatal(err)
		}
		b, _ := io.ReadAll(r.Body)
		r.Body.Close()
		if !reflect.DeepEqual(strings.TrimSpace(string(b)), `["b","a"]`) {
			t.Fatal(string(b))
		}
	}
}
