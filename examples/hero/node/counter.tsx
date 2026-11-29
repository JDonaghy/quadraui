import { App } from "@quadraui/node/app";

class Counter {
  count = 0;

  view() {
    return (
      <column>
        <text id="count">Count: {this.count}</text>
        <row size="content">
          <button id="dec" label="-" onClick={() => this.count--} />
          <button id="inc" label="+" onClick={() => this.count++} />
        </row>
      </column>
    );
  }
}

if (require.main === module) {
  const counter = new Counter();
  const app = new App({ view: () => counter.view() });
  if (process.argv.includes("--gui")) app.runNative("Counter");
  else app.runTui(); // q quits
}
module.exports = { Counter };
