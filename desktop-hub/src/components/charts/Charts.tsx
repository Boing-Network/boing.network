/**
 * Small dependency-free SVG charts for the Hub dashboards (dark surface only).
 * One series per line chart, recessive grid, 2px lines, hover crosshair + tooltip,
 * reference lines labelled in text ink. Colors come from charts.css roles.
 */
import { useEffect, useId, useMemo, useRef, useState } from "react";
import "./charts.css";

export interface Point {
  x: number;
  y: number;
}

type Fmt = (v: number) => string;

const DEFAULT_W = 560;

/** Rendered width of an element, so the SVG draws at 1:1 and text stays at its real size. */
function useWidth<T extends HTMLElement>(): [React.RefObject<T>, number] {
  const ref = useRef<T>(null);
  const [w, setW] = useState(DEFAULT_W);
  useEffect(() => {
    const el = ref.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(([e]) => setW(Math.max(200, Math.round(e.contentRect.width))));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return [ref, w];
}
const PAD = { top: 12, right: 16, bottom: 26, left: 52 };

function niceTicks(min: number, max: number, count = 4): number[] {
  if (max === min) return [min];
  const span = max - min;
  const step0 = span / count;
  const mag = 10 ** Math.floor(Math.log10(step0));
  const step = [1, 2, 2.5, 5, 10].map((m) => m * mag).find((s) => span / s <= count) ?? mag * 10;
  const out: number[] = [];
  for (let v = Math.ceil(min / step) * step; v <= max + 1e-9; v += step) out.push(Number(v.toFixed(10)));
  return out;
}

/** Nearest point by x for the hover layer. */
function nearest(points: Point[], x: number): Point | null {
  let best: Point | null = null;
  for (const p of points) if (!best || Math.abs(p.x - x) < Math.abs(best.x - x)) best = p;
  return best;
}

export interface LineChartProps {
  title: string;
  /** Data points, x ascending. */
  points: Point[];
  height?: number;
  yDomain?: [number, number];
  formatX: Fmt;
  formatY: Fmt;
  /** Dashed horizontal reference line, labelled at the right end. */
  reference?: { y: number; label: string };
  /** Stepped line (for counts that change in jumps). */
  step?: boolean;
  /** Highlighted marker with its own label (e.g. "you"). */
  marker?: { x: number; label: string };
  empty?: string;
  /** Short line under the chart: source and caveats. */
  note?: React.ReactNode;
  xTickFormat?: Fmt;
  /** Y axis tick labels (defaults to formatY). */
  yTickFormat?: Fmt;
}

export function LineChart({
  title,
  points,
  height = 180,
  yDomain,
  formatX,
  formatY,
  reference,
  step,
  marker,
  empty = "Not enough data yet.",
  note,
  xTickFormat,
  yTickFormat,
}: LineChartProps): React.ReactElement {
  const [wrapRef, W] = useWidth<HTMLDivElement>();
  const svgRef = useRef<SVGSVGElement>(null);
  const [hover, setHover] = useState<Point | null>(null);
  const titleId = useId();
  const H = height;
  const iw = W - PAD.left - PAD.right;
  const ih = H - PAD.top - PAD.bottom;

  const geom = useMemo(() => {
    if (points.length < 2) return null;
    const xs = points.map((p) => p.x);
    const ys = points.map((p) => p.y);
    const x0 = Math.min(...xs);
    const x1 = Math.max(...xs);
    let [y0, y1] = yDomain ?? [Math.min(...ys, reference?.y ?? Infinity), Math.max(...ys, reference?.y ?? -Infinity)];
    if (!yDomain) {
      const padY = (y1 - y0) * 0.08 || Math.abs(y1) * 0.05 || 1;
      y0 = Math.max(0, y0 - padY);
      y1 = y1 + padY;
    }
    const sx = (x: number) => PAD.left + ((x - x0) / (x1 - x0 || 1)) * iw;
    const sy = (y: number) => PAD.top + ih - ((y - y0) / (y1 - y0 || 1)) * ih;
    let d = "";
    points.forEach((p, i) => {
      if (i === 0) d += `M${sx(p.x)},${sy(p.y)}`;
      else if (step) d += `H${sx(p.x)}V${sy(p.y)}`;
      else d += `L${sx(p.x)},${sy(p.y)}`;
    });
    const area = `${d}V${PAD.top + ih}H${sx(points[0].x)}Z`;
    return { x0, x1, y0, y1, sx, sy, d, area, yTicks: niceTicks(y0, y1), xTicks: [x0, (x0 + x1) / 2, x1] };
  }, [points, yDomain, reference?.y, step, iw, ih, W]);

  const onMove = (e: React.PointerEvent<SVGSVGElement>) => {
    if (!geom || !svgRef.current) return;
    const r = svgRef.current.getBoundingClientRect();
    const px = ((e.clientX - r.left) / r.width) * W;
    const x = geom.x0 + ((px - PAD.left) / iw) * (geom.x1 - geom.x0);
    setHover(nearest(points, x));
  };

  const last = points[points.length - 1];

  return (
    <figure className="hc">
      <figcaption id={titleId} className="hc__title">
        {title}
      </figcaption>
      <div ref={wrapRef}>
      {!geom ? (
        <div className="hc__empty" style={{ height: H }}>
          {empty}
        </div>
      ) : (
        <div className="hc__plot">
          <svg
            ref={svgRef}
            viewBox={`0 0 ${W} ${H}`}
            width={W}
            height={H}
            role="img"
            aria-labelledby={titleId}
            onPointerMove={onMove}
            onPointerLeave={() => setHover(null)}
          >
            {geom.yTicks.map((t) => (
              <g key={t}>
                <line className="hc__grid" x1={PAD.left} x2={W - PAD.right} y1={geom.sy(t)} y2={geom.sy(t)} />
                <text className="hc__tick" x={PAD.left - 8} y={geom.sy(t)} textAnchor="end" dominantBaseline="middle">
                  {(yTickFormat ?? formatY)(t)}
                </text>
              </g>
            ))}
            {geom.xTicks.map((t, i) => (
              <text
                key={i}
                className="hc__tick"
                x={geom.sx(t)}
                y={H - 6}
                textAnchor={i === 0 ? "start" : i === 2 ? "end" : "middle"}
              >
                {(xTickFormat ?? formatX)(t)}
              </text>
            ))}
            <path className="hc__area" d={geom.area} />
            <path className="hc__line" d={geom.d} />
            {reference && reference.y >= geom.y0 && reference.y <= geom.y1 && (
              <g>
                <line className="hc__ref" x1={PAD.left} x2={W - PAD.right} y1={geom.sy(reference.y)} y2={geom.sy(reference.y)} />
                <text className="hc__ref-label" x={W - PAD.right} y={geom.sy(reference.y) - 5} textAnchor="end">
                  {reference.label}
                </text>
              </g>
            )}
            {marker && marker.x >= geom.x0 && marker.x <= geom.x1 && (
              <g>
                {(() => {
                  const mp = nearest(points, marker.x)!;
                  return (
                    <>
                      <circle className="hc__marker" cx={geom.sx(mp.x)} cy={geom.sy(mp.y)} r={5} />
                      <text className="hc__marker-label" x={geom.sx(mp.x) + 8} y={geom.sy(mp.y) - 8}>
                        {marker.label}
                      </text>
                    </>
                  );
                })()}
              </g>
            )}
            {!marker && <circle className="hc__dot" cx={geom.sx(last.x)} cy={geom.sy(last.y)} r={4} />}
            {hover && (
              <g pointerEvents="none">
                <line className="hc__cross" x1={geom.sx(hover.x)} x2={geom.sx(hover.x)} y1={PAD.top} y2={PAD.top + ih} />
                <circle className="hc__dot" cx={geom.sx(hover.x)} cy={geom.sy(hover.y)} r={4} />
              </g>
            )}
          </svg>
          {hover && (
            <div
              className="hc__tip"
              style={{
                left: `${(geom.sx(hover.x) / W) * 100}%`,
                top: `${(geom.sy(hover.y) / H) * 100}%`,
              }}
            >
              <div className="hc__tip-x">{formatX(hover.x)}</div>
              <div className="hc__tip-y">{formatY(hover.y)}</div>
            </div>
          )}
        </div>
      )}
      </div>
      {note && <div className="hc__note">{note}</div>}
    </figure>
  );
}

/** Compact axis number: 1,200 -> 1.2k, 416,666 -> 417k. */
export function compactNumber(v: number): string {
  return new Intl.NumberFormat(undefined, { notation: "compact", maximumFractionDigits: 1 }).format(v);
}

/** One horizontal bar split into labelled parts (e.g. proposed vs missed). */
export function SplitBar({
  title,
  parts,
  note,
}: {
  title: string;
  parts: { label: string; value: number; tone: "series" | "critical" | "muted" }[];
  note?: React.ReactNode;
}): React.ReactElement {
  const total = parts.reduce((s, p) => s + p.value, 0);
  const [hover, setHover] = useState<number | null>(null);
  return (
    <figure className="hc">
      <figcaption className="hc__title">{title}</figcaption>
      {total === 0 ? (
        <div className="hc__empty" style={{ height: 48 }}>
          Nothing scheduled yet.
        </div>
      ) : (
        <>
          <div className="hc__split" role="img" aria-label={parts.map((p) => `${p.label} ${p.value}`).join(", ")}>
            {parts
              .filter((p) => p.value > 0)
              .map((p, i) => (
                <div
                  key={p.label}
                  className={`hc__seg hc__seg--${p.tone}`}
                  style={{ flexGrow: p.value, opacity: hover == null || hover === i ? 1 : 0.55 }}
                  onPointerEnter={() => setHover(i)}
                  onPointerLeave={() => setHover(null)}
                  title={`${p.label}: ${p.value.toLocaleString()} (${((p.value / total) * 100).toFixed(1)}%)`}
                />
              ))}
          </div>
          <div className="hc__legend">
            {parts.map((p) => (
              <span key={p.label} className="hc__legend-item">
                <span className={`hc__swatch hc__seg--${p.tone}`} />
                {p.label} <strong>{p.value.toLocaleString()}</strong>
                <span className="hc__muted">({((p.value / total) * 100).toFixed(1)}%)</span>
              </span>
            ))}
          </div>
        </>
      )}
      {note && <div className="hc__note">{note}</div>}
    </figure>
  );
}

/** A thin bar for a table cell (0-100), with a tick at `threshold`. */
export function CellBar({ value, threshold }: { value: number; threshold?: number }): React.ReactElement {
  const v = Math.max(0, Math.min(100, value));
  const below = threshold != null && v < threshold;
  return (
    <span className="hc__cellbar" aria-hidden="true">
      <span className={`hc__cellbar-fill ${below ? "hc__seg--critical" : "hc__seg--series"}`} style={{ width: `${v}%` }} />
      {threshold != null && <span className="hc__cellbar-tick" style={{ left: `${threshold}%` }} />}
    </span>
  );
}
