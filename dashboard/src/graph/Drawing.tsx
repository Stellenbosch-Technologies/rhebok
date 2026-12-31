import { useEffect, useMemo, useRef, useState, type ReactNode, type Ref } from "react";
import ForceGraph2D, { type ForceGraphMethods } from "react-force-graph-2d";
import { PALETTE, type Graph } from "../api";
import { linesBetween, type Dot } from "./dots";
import { drawNames, NODE_REL_SIZE, nodeRadius, nodeValue } from "./names";
import { describeDrawing, nameInDrawing } from "./words";

type Props = {
  graph: Graph;
  dots: Dot[];
  notShown: string | null;
  highlight: Set<string>;
  chosen: Dot | null;
  moveTo: { id: string } | null;
  place: Ref<HTMLDivElement>;
  legend: ReactNode;
  onChoose: (id: string) => void;
};

const LINE = "#8F8A7F";
const MOVE_MS = 400;
const ZOOM_TO_ONE = 1.5;
const LARGEST_WHOLE = 2;
const EDGE = 48;
const FEW_ENOUGH_TO_SHOW_WHOLE = 300;

const moveTime = () => (window.matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : MOVE_MS);

function tip(dot: Dot): string {
  const words = document.createElement("span");
  words.className = "graph-tip";
  words.textContent = nameInDrawing(dot);
  return words.outerHTML;
}

export function Drawing({ graph, dots, notShown, highlight, chosen, moveTo, place, legend, onChoose }: Props) {
  const view = useRef<ForceGraphMethods>(undefined);
  const followed = useRef<string | null>(null);
  const isSettling = useRef(true);
  const isUntouched = useRef(true);
  const mustFit = useRef(true);

  // react-force-graph-2d doesn't observe its container — it sizes the canvas
  // from explicit width/height props (falling back to the whole window), so
  // without this the canvas renders at 0x0 inside our flex/rounded panel.
  const viewportRef = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  useEffect(() => {
    const el = viewportRef.current;
    if (!el) return;
    const ro = new ResizeObserver(([entry]) => {
      const { width, height } = entry.contentRect;
      // A hidden tab measures 0x0. `App` keeps visited tabs mounted so the
      // graph is not refetched and re-simulated on every visit, which means
      // this fires with zeroes each time the user switches away. Taking that
      // measurement would collapse the canvas and it would come back empty,
      // so the last real size stands until a real one replaces it.
      if (width === 0 || height === 0) return;
      mustFit.current = true;
      setSize({ width, height });
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const data = useMemo(() => ({ nodes: dots, links: linesBetween(graph, dots) }), [graph, dots]);
  const inOrder = useMemo(() => {
    const rank = (dot: Dot) => (dot.id === chosen?.id ? 2 : highlight.has(dot.id) ? 1 : 0);
    return [...dots].sort((a, b) => rank(b) - rank(a) || b.lines - a.lines);
  }, [dots, highlight, chosen?.id]);
  const words = useMemo(() => describeDrawing(dots, notShown), [dots, notShown]);

  const isOnScreen = () => Boolean(viewportRef.current?.clientWidth);
  const showsWhole = () => isUntouched.current && dots.length <= FEW_ENOUGH_TO_SHOW_WHOLE;

  const centre = (id: string, ms: number) => {
    if (!isOnScreen()) return;
    const dot = dots.find((d) => d.id === id);
    if (dot?.x !== undefined && dot.y !== undefined) view.current?.centerAt(dot.x, dot.y, ms);
  };

  useEffect(() => {
    followed.current = moveTo?.id ?? null;
    if (!moveTo || !view.current) return;
    isUntouched.current = false;
    const ms = isSettling.current ? 0 : moveTime();
    if (view.current.zoom() < ZOOM_TO_ONE) view.current.zoom(ZOOM_TO_ONE, ms);
    centre(moveTo.id, ms);
  }, [moveTo]);

  const letGo = () => {
    followed.current = null;
    isUntouched.current = false;
  };

  const fitAll = (ms: number) => {
    const box = isOnScreen() && view.current?.getGraphBbox();
    if (!box || size.width === 0) return;
    mustFit.current = false;
    const [left, right] = box.x;
    const [top, bottom] = box.y;
    const zoom = Math.min(LARGEST_WHOLE, (size.width - 2 * EDGE) / (right - left), (size.height - 2 * EDGE) / (bottom - top));
    view.current?.centerAt((left + right) / 2, (top + bottom) / 2, ms);
    view.current?.zoom(zoom, ms);
  };

  useEffect(() => {
    if (followed.current) centre(followed.current, 0);
    if (!chosen || chosen.x === undefined || chosen.y === undefined || !view.current) return;
    const { x, y } = view.current.graph2ScreenCoords(chosen.x, chosen.y);
    if (x < 0 || y < 0 || x > size.width || y > size.height) centre(chosen.id, 0);
  }, [size]);

  const showAll = () => {
    letGo();
    fitAll(moveTime());
  };

  const nameThem = (ctx: CanvasRenderingContext2D, zoom: number) => {
    if (!view.current) return;
    const start = view.current.screen2GraphCoords(0, 0);
    const end = view.current.screen2GraphCoords(size.width, size.height);
    drawNames(ctx, zoom, { left: start.x, top: start.y, right: end.x, bottom: end.y }, inOrder, (dot) => dot.id === chosen?.id || highlight.has(dot.id));
    if ((isSettling.current || mustFit.current) && showsWhole()) fitAll(0);
  };

  return (
    <div className="graph-figure">
      <div className="graph-drawing graph-grid" role="img" aria-label={words} tabIndex={-1} ref={place} onPointerDownCapture={letGo} onWheelCapture={letGo}>
        <div className="graph-canvas" ref={viewportRef}>
          <ForceGraph2D
            ref={view}
            width={size.width}
            height={size.height}
            graphData={data}
            backgroundColor="rgba(0,0,0,0)"
            nodeLabel={(n: any) => tip(n)}
            nodeRelSize={NODE_REL_SIZE}
            nodeVal={nodeValue}
            nodeColor={(n: any) => n.color}
            linkColor={() => LINE}
            nodeCanvasObjectMode={() => "after"}
            nodeCanvasObject={(n: any, ctx) => {
              const isChosen = chosen?.id === n.id;
              if (!isChosen && !highlight.has(n.id)) return;
              ctx.beginPath();
              ctx.arc(n.x, n.y, nodeRadius(n) + (isChosen ? 3 : 2), 0, 2 * Math.PI);
              ctx.strokeStyle = PALETTE.sun;
              ctx.lineWidth = isChosen ? 3 : 1.5;
              ctx.stroke();
            }}
            onRenderFramePost={nameThem}
            onEngineTick={() => {
              isSettling.current = true;
              if (followed.current) centre(followed.current, 0);
            }}
            onEngineStop={() => { isSettling.current = false; }}
            onNodeClick={(n: any) => onChoose(n.id)}
          />
        </div>
        {dots.length === 0 && <p className="graph-nothing">There is nothing to draw. {notShown}</p>}
      </div>
      <div className="graph-foot">
        {legend}
        <button type="button" className="text-button" onClick={showAll}>Show the whole drawing</button>
      </div>
    </div>
  );
}
