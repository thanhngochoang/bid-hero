import assert from "node:assert/strict";
import { test } from "node:test";
import { chartMarkup, indexAt, layout, linePath, niceMax, type LineChart } from "./lineChart.ts";

// 100 px wide and 100 px high inside the margins.
const chart = (values: (number | null)[], more: Partial<LineChart> = {}): LineChart => ({
  values,
  seconds: 10,
  width: 154,
  height: 132,
  ...more,
});

test("the scale ends at a round number that fits everything", () => {
  assert.deepEqual([0, 0.3, 1, 3, 247, 388, 611, 1204].map(niceMax), [1, 0.4, 1, 4, 400, 400, 800, 2000]);
  assert.equal(layout(chart([20], { limit: 500 })).max, 600);
});

test("a second without a value leaves a gap", () => {
  assert.equal(linePath(chart([0, 100, null, 50])), "M54 114h0L64 14M84 64h0");
  assert.equal(linePath(chart([])), "");
});

test("finds the second under the pointer", () => {
  const c = chart([1, 2, 3]);
  assert.deepEqual([0, 54, 66, 150].map((x) => indexAt(c, x)), [0, 0, 1, 2]);
  assert.equal(indexAt(chart([]), 60), null);
});

test("draws the limit and stays valid without data", () => {
  assert.match(chartMarkup(chart([10], { limit: 500 })), /chart-limit/);
  const empty = chartMarkup(chart([]));
  assert.ok(!empty.includes("NaN") && !empty.includes("chart-dot") && !empty.includes("chart-limit"));
});
