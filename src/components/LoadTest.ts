/** The load test window: settings, live charts, and the result. */
import { listen } from "@tauri-apps/api/event";
import type { LoadPlan, LoadProgress, LoadReport, LoadStep, LoadTimes } from "../types";
import { invoke } from "../utils/bridge";
import { $ } from "../utils/format";
import { html, raw, setHtml } from "../utils/html";
import { chartMarkup, formatNumber, indexAt, layout, type LineChart } from "../utils/lineChart";
import { showToast } from "./Toast";

export interface LoadTestTarget {
  workspacePath: string;
  relFile: string;
  /** Only this request instead of the whole file. */
  index?: number;
  title: string;
  env: string | null;
  /** The file's `# @load` lines. */
  settings: [string, string][];
  /** Called with all `# @load` lines after they were saved. */
  onSaved: (settings: [string, string][]) => void;
}

const FIELDS = [
  { id: "loadUsers", name: "users", preset: "10" },
  { id: "loadDuration", name: "duration", preset: "30" },
  { id: "loadRamp", name: "ramp", preset: "0" },
  { id: "loadMaxP95", name: "max-p95", preset: "" },
  { id: "loadMaxErrors", name: "max-errors", preset: "1" },
];

let target: LoadTestTarget | null = null;
type State = "idle" | "starting" | "running" | "stopping";
let state: State = "idle";
/** Events of any other run are from a test that the user has already closed. */
let run = 0;
let rampSeconds = 0;

const field = (id: string) => $<HTMLInputElement>(id);
const ms = (value?: number | null) => (value == null ? "–" : formatNumber(value));
const percent = (value: number) => `${value.toLocaleString("en-US", { maximumFractionDigits: 2 })}%`;

class ChartView {
  private chart: LineChart = { values: [], seconds: 1, width: 0, height: 120 };
  private pointer: number | null = null;
  private box: HTMLElement;
  private unit: string;

  constructor(id: string, unit: string) {
    this.box = $(id);
    this.unit = unit;
    this.box.addEventListener("pointermove", (e) => {
      const rect = this.box.getBoundingClientRect();
      this.pointer = ((e.clientX - rect.left) / rect.width) * this.chart.width;
      this.renderHover();
    });
    this.box.addEventListener("pointerleave", () => {
      this.pointer = null;
      this.renderHover();
    });
    new ResizeObserver(() => {
      if (this.box.clientWidth && this.box.clientWidth !== this.chart.width) this.render();
    }).observe(this.box);
  }

  reset(seconds: number, limit: number | null) {
    this.chart = { ...this.chart, values: [], seconds, limit };
    this.render();
  }

  /** `index` 0 is the first measured second. */
  add(index: number, value: number | null) {
    const { values } = this.chart;
    while (values.length < index) values.push(null);
    values[index] = value;
    this.render();
  }

  private render() {
    this.chart.width = this.box.clientWidth || 340;
    const { width, height } = this.chart;
    const svg = this.box.querySelector("svg")!;
    svg.setAttribute("viewBox", `0 0 ${width} ${height}`);
    setHtml(svg, html`${raw(chartMarkup(this.chart))}<line class="chart-cursor" visibility="hidden"/>`);
    this.renderHover();
  }

  private renderHover() {
    const tip = this.box.querySelector<HTMLElement>(".chart-tip")!;
    const cursor = this.box.querySelector("svg .chart-cursor");
    const index = this.pointer === null ? null : indexAt(this.chart, this.pointer);
    tip.classList.toggle("hidden", index === null);
    cursor?.setAttribute("visibility", index === null ? "hidden" : "visible");
    if (index === null || !cursor) return;
    const { x, top, bottom } = layout(this.chart);
    const at = x(index);
    for (const [name, value] of Object.entries({ x1: at, x2: at, y1: top, y2: bottom })) {
      cursor.setAttribute(name, String(value));
    }
    const value = this.chart.values[index];
    const strong = document.createElement("b");
    strong.textContent = value === null ? "No response" : `${formatNumber(value)} ${this.unit}`;
    tip.replaceChildren(strong, ` second ${index + 1}`);
    const leftHalf = at < this.chart.width / 2;
    tip.style.left = leftHalf ? `${at + 8}px` : "";
    tip.style.right = leftHalf ? "" : `${this.chart.width - at + 8}px`;
  }
}

let rateChart: ChartView;
let p95Chart: ChartView;

function setState(next: State) {
  state = next;
  const idle = next === "idle";
  for (const el of $("loadModal").querySelectorAll<HTMLInputElement>(".load-form input")) el.disabled = !idle;
  $<HTMLButtonElement>("loadSaveBtn").disabled = !idle;
  $("loadStartBtn").classList.toggle("hidden", !idle);
  const stop = $<HTMLButtonElement>("loadStopBtn");
  stop.classList.toggle("hidden", idle);
  stop.disabled = next === "stopping";
  stop.textContent = next === "stopping" ? "Stopping…" : "Stop";
}

const readFields = (): [string, string][] =>
  FIELDS.map(({ id, name }) => {
    const value = field(id).value.trim();
    // An empty limit must also switch off the one in the file.
    return [name, name === "max-p95" && !value ? "none" : value];
  });

function showNumbers(numbers: { requests_per_second: number; errors_percent: number; times: LoadTimes | null } | null, time: string) {
  $("loadRate").textContent = numbers ? formatNumber(numbers.requests_per_second) : "–";
  $("loadP95").textContent = ms(numbers?.times?.p95_ms);
  $("loadErrors").textContent = numbers ? percent(numbers.errors_percent) : "–";
  $("loadTime").textContent = time;
}

function showSteps(steps: LoadStep[]) {
  $("loadSteps").replaceChildren(
    ...steps.map((step) => {
      const row = document.createElement("tr");
      const cells = [
        step.name,
        step.requests.toLocaleString("en-US"),
        step.failed.toLocaleString("en-US"),
        ms(step.times?.p50_ms),
        ms(step.times?.p95_ms),
      ];
      row.append(
        ...cells.map((text, i) => {
          const cell = document.createElement("td");
          cell.textContent = text;
          if (i === 0) cell.title = text;
          return cell;
        })
      );
      return row;
    })
  );
}

function showProgress(p: LoadProgress) {
  const time = `${p.elapsed_s} / ${p.total_s} s`;
  if (!p.last_second) {
    showNumbers(null, time);
    $("loadNote").textContent = "Adding users. Measuring starts when all of them are in.";
    return;
  }
  if (state === "running") $("loadNote").textContent = "";
  showNumbers(p, time);
  showSteps(p.steps);
  const second = p.elapsed_s - rampSeconds - 1;
  rateChart.add(second, p.last_second.requests_per_second);
  p95Chart.add(second, p.last_second.p95_ms);
}

/** The result in words, such as "PASS: p95 388 ms (limit 500 ms), errors 0.21% (limit 1%)". */
function verdict(report: LoadReport): string {
  if (report.stopped_early) return "STOPPED EARLY: this does not count as a pass.";
  if (!report.requests) return "FAIL: no request was finished.";
  const checks = [...report.checks].reverse().map(({ name, actual, limit, passed }) => {
    const [label, show] =
      name === "max-p95" ? ["p95", (v: number) => `${formatNumber(v)} ms`] : ["errors", percent];
    const value = actual === null ? "unknown" : show(actual);
    return `${label} ${value} ${passed ? "within" : "over"} the limit of ${show(limit)}`;
  });
  return `${report.passed ? "PASS" : "FAIL"}: ${checks.join(", ")}`;
}

function showReport(report: LoadReport) {
  showNumbers(report, `${Math.round(report.duration_s)} s`);
  showSteps(report.steps);
  const el = $("loadVerdict");
  el.textContent = verdict(report);
  el.classList.toggle("assert-pass", report.passed);
  el.classList.toggle("assert-fail", !report.passed && !report.stopped_early);
  const notes = report.failures.map((f) => `${f.kind}: ${f.count.toLocaleString("en-US")}`);
  if (report.cut_off) notes.push(`${report.cut_off} still running at the end, not counted`);
  $("loadNote").textContent = [notes.join(" · "), ...report.warnings].filter(Boolean).join("\n");
}

function clearResult() {
  $("loadError").textContent = "";
  $("loadVerdict").textContent = "";
  $("loadVerdict").classList.remove("assert-pass", "assert-fail");
  $("loadNote").textContent = "";
  $("loadResult").classList.add("hidden");
  showNumbers(null, "–");
  showSteps([]);
}

async function start() {
  if (!target || state !== "idle") return;
  const { workspacePath, relFile, index, env } = target;
  const id = ++run;
  clearResult();
  setState("starting");
  try {
    const plan = await invoke<LoadPlan>("start_load_test", {
      request: {
        run: id,
        workspace_path: workspacePath,
        rel_file: relFile,
        index: index ?? null,
        active_env: env,
        settings: readFields(),
      },
    });
    if (id !== run) return;
    rampSeconds = plan.ramp_s;
    $("loadResult").classList.remove("hidden");
    rateChart.reset(plan.duration_s, null);
    p95Chart.reset(plan.duration_s, plan.max_p95_ms);
    const limit = plan.max_p95_ms === null ? "" : `, dashed: limit ${formatNumber(plan.max_p95_ms)}`;
    $("loadP95Caption").textContent = `p95 of each second (ms)${limit}`;
    // It may have ended already, or been stopped.
    if ((state as State) === "starting") setState("running");
  } catch (err) {
    if (id === run) fail(String(err));
  }
}

function fail(message: string) {
  $("loadError").textContent = message;
  setState("idle");
}

function stop() {
  if (state !== "starting" && state !== "running") return;
  setState("stopping");
  invoke("stop_load_test").catch((err) => console.warn("Could not stop the load test:", err));
}

async function save() {
  if (!target) return;
  const { workspacePath, relFile, onSaved } = target;
  $("loadError").textContent = "";
  try {
    const settings = await invoke<[string, string][]>("save_load_settings", {
      path: `${workspacePath}/${relFile}`,
      settings: readFields(),
    });
    onSaved(settings);
    showToast(`Load test settings saved to ${relFile}`);
  } catch (err) {
    $("loadError").textContent = String(err);
  }
}

export function openLoadTest(next: LoadTestTarget) {
  closeLoadTest();
  target = next;
  $("loadTitle").textContent = `Load test: ${next.title}`;
  $("loadEnv").textContent = next.env ? `Environment: ${next.env}` : "No environment";
  for (const { id, name, preset } of FIELDS) {
    const saved = next.settings.filter(([n]) => n === name).pop()?.[1];
    field(id).value = saved === undefined ? preset : saved === "none" ? "" : saved.replace(/^(\d+)\s*(s|ms|%)$/, "$1");
  }
  $("loadSaveBtn").classList.toggle("hidden", next.relFile.toLowerCase().endsWith(".bru"));
  $("loadResult").classList.add("hidden");
  $("loadError").textContent = "";
  $("loadVerdict").textContent = "";
  setState("idle");
  $("loadModal").classList.remove("hidden");
}

/** Closing the window also stops the test. */
export function closeLoadTest() {
  if (!target) return;
  stop();
  target = null;
  run += 1;
  $("loadModal").classList.add("hidden");
}

export function setupLoadTest() {
  rateChart = new ChartView("loadRateChart", "req/s");
  p95Chart = new ChartView("loadP95Chart", "ms");
  $("loadCloseBtn").onclick = closeLoadTest;
  $("loadStartBtn").onclick = start;
  $("loadStopBtn").onclick = stop;
  $("loadSaveBtn").onclick = save;
  const failed = (err: unknown) => console.warn("Load tests are unavailable:", err);
  listen<{ run: number; progress: LoadProgress }>("load-progress", ({ payload }) => {
    if (payload.run === run) showProgress(payload.progress);
  }).catch(failed);
  listen<{ run: number; report: LoadReport | null; error: string | null }>("load-finished", ({ payload }) => {
    if (payload.run !== run) return;
    if (!payload.report) return fail(payload.error ?? "The load test failed");
    showReport(payload.report);
    setState("idle");
  }).catch(failed);
}
