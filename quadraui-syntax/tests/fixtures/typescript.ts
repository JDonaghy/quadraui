// comment
interface Shape { area(): number; }
type Id = string;

export class Circle implements Shape {
  constructor(private r: number) {}
  area(): number {
    return Math.PI * this.r ** 2;
  }
}

function make(id: Id, r?: number): Circle {
  if (r === undefined) { throw new Error("no r"); }
  return new Circle(r);
}
