package main

import (
	"encoding/json"
	"fmt"
	"os"

	"example.invalid/shop/store"
)

func main() {
	s := store.New()
	for i := 0; i < 200000; i++ {
		s.Add(fmt.Sprintf("c%03d", i*7919%997), i%1000)
	}
	json.NewEncoder(os.Stdout).Encode(s.Top(5))
}
