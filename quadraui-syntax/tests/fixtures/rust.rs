//! Module doc.
use std::collections::HashMap;

#[derive(Debug)]
pub struct Point<'a> {
    x: i32,
    name: &'a str,
}

/* block
   comment */
fn main() {
    let mut p = Point { x: 1, name: "héllo\n" };
    if p.x > 0 && true {
        println!("{}", p.x);
    }
    let v: Vec<u8> = Vec::new();
    p.x += 2.5 as i32;
}
