// comment
package main

import "fmt"

type Point struct {
	X int
}

func (p *Point) Move(dx int) {
	p.X += dx
}

func main() {
	p := Point{X: 1}
	for i := range []int{1, 2} {
		fmt.Println(`raw`, "s\n", 'c', i, 1.5, nil, true)
	}
}
