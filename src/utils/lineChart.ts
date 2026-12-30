/** Geometry and markup of a line chart with one value per second. */

export interface LineChart {
  /** Null where a second has no value; the line has a gap there. */
  values: (number | null)[];
  /** Seconds on the x axis. */
  seconds: number;
  width: number;
  height: number;
  /** Drawn as a dashed line. */
  limit?: number | null;
}

const MARGIN = { left: 44, right: 10, top: 14, bottom: 18 };

/** A round number of at least `max`, with half of it round too. */
export function niceMax(max: number): number {
  if (!(max > 0)) return 1;
  const power = 10 ** Math.floor(Math.log10(max));
  return ([1, 2, 4, 6, 8, 10].find((step) => step * power >= max * 0.999999) ?? 10) * power;
}

export const formatNumber = (value: number, unit = "") =>
  value.toLocaleString("en-US", { maximumFractionDigits: value < 10 ? 1 : 0 }) + unit;

export function layout({ values, seconds, width, height, limit }: LineChart) {
  const max = niceMax(Math.max(limit ?? 0, ...values.map((v) => v ?? 0)));
  const right = width - MARGIN.right;
  const bottom = height - MARGIN.bottom;
  const round = (n: number) => Math.round(n * 10) / 10;
  /** `index` 0 is the first second, which ends at 1. */
  const x = (index: number) => round(MARGIN.left + ((index + 1) / Math.max(seconds, 1)) * (right - MARGIN.left));
  const y = (value: number) => round(bottom - (value / max) * (bottom - MARGIN.top));
  return { max, left: MARGIN.left, right, top: MARGIN.top, bottom, x, y };
}

export function linePath(chart: LineChart): string {
  const { x, y } = layout(chart);
  let drawing = false;
  let path = "";
  chart.values.forEach((value, i) => {
    if (value === null) {
      drawing = false;
      return;
    }
    // `h0` shows a point that has no neighbours as a dot.
    path += drawing ? `L${x(i)} ${y(value)}` : `M${x(i)} ${y(value)}h0`;
    drawing = true;
  });
  return path;
}

/** The value nearest to a horizontal position, if there is one. */
export function indexAt(chart: LineChart, x: number): number | null {
  const { left, right } = layout(chart);
  if (!chart.values.length) return null;
  const index = Math.round(((x - left) / (right - left)) * chart.seconds) - 1;
  return Math.min(Math.max(index, 0), chart.values.length - 1);
}

/** The chart as SVG elements. Contains only numbers, so it needs no escaping. */
export function chartMarkup(chart: LineChart): string {
  const { max, left, right, bottom, x, y } = layout(chart);
  const grid = [0, max / 2, max]
    .map(
      (v) => `<line class="chart-grid" x1="${left}" x2="${right}" y1="${y(v)}" y2="${y(v)}"/>
      <text class="chart-label" x="${left - 6}" y="${y(v) + 3.5}" text-anchor="end">${formatNumber(v)}</text>`
    )
    .join("");
  const last = chart.values.length - 1;
  const end = chart.values[last] ?? null;
  const { limit } = chart;
  return `${grid}
    <text class="chart-label" x="${left}" y="${bottom + 14}">0</text>
    <text class="chart-label" x="${right}" y="${bottom + 14}" text-anchor="end">${chart.seconds} s</text>
    ${
      limit
        ? `<line class="chart-limit" x1="${left}" x2="${right}" y1="${y(limit)}" y2="${y(limit)}"/>`
        : ""
    }
    <path class="chart-line" d="${linePath(chart)}"/>
    ${end === null ? "" : `<circle class="chart-dot" r="4" cx="${x(last)}" cy="${y(end)}"/>`}`;
}
