// comment
type Props = { name: string };

export function Hello(props: Props) {
  const greeting = "hi";
  return <div className="x">{greeting} {props.name}</div>;
}
