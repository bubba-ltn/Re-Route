import { dbToPct } from "../levels";
import { useEffect, useMemo, useState } from "react";
import {
  BaseEdge, Background, Connection, ConnectionMode, Edge, EdgeLabelRenderer, EdgeProps, getBezierPath, Handle,
  Node as RFNode, NodeProps, Position, ReactFlow, ReactFlowProvider, useReactFlow, useStore as useFlowStore,
  ConnectionLineComponentProps, InternalNode,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { Device, key, useStore } from "../store";
import { Meter } from "./Meter";
import { addMonitorDevice, removeMonitorDevice } from "../actions";
import { inTauri, listCatalog } from "../engine";
import { dragLine, Kind, NodeDots } from "../dragLine";

type PortData = { side: "src" | "sink" | "mon"; id: number; name: string; kind: string; sub?: string; device?: Device };

const isVirtual = (n: string) => /virtual|cable|vb-audio|voicemeeter|elgato|re-route/i.test(n);
/** The invisible handle that covers a whole node, so a cable can be dragged from anywhere on it. */
const COVER: React.CSSProperties = { left: 0, top: 0, right: "auto", bottom: "auto", width: "100%", height: "100%", transform: "none", opacity: 0, borderRadius: 8, border: 0, background: "transparent" };

function PortNode({ data }: NodeProps<RFNode<PortData>>) {
  const level = useStore(s => (data.side === "src" ? s.srcMeter[data.id] : data.side === "sink" ? s.sinkMeter[data.id] : 0) ?? 0);
  // A monitor glows while it is being fed signal: some output monitored on it is audible.
  const hearing = useStore(s => data.side === "mon" && s.sinks.some(k =>
    !s.sinkMute[k.id] && (s.sinkMeter[k.id] ?? 0) > 0.01 && !!k.monitors?.some(d => d.id === data.device?.id) && !k.missing?.includes(data.device!.id)));
  return (
    <div className={`port ${data.side} ${data.kind}${hearing ? " live" : ""}`}>
      <div className="pname">{data.name}</div>
      {data.sub && <div className="psub">{data.sub}</div>}
      {data.side !== "mon" && <Meter level={level} />}
      {data.side !== "src" && <Handle id="in" type="target" position={Position.Left} />}
      {data.side !== "mon" && <Handle id="out" type="source" position={Position.Right} />}
      <Handle id="drag" type="source" position={Position.Right} style={COVER} />
    </div>
  );
}

function CableEdge({ id, sourceX, sourceY, targetX, targetY, sourcePosition, targetPosition, data }: EdgeProps<Edge<{ s: number; k: number }>>) {
  const [path, lx, ly] = getBezierPath({ sourceX, sourceY, targetX, targetY, sourcePosition, targetPosition });
  const db = useStore(s => s.xp[key(data!.s, data!.k)] ?? 0);
  const setXp = useStore(s => s.setXp);
  const disconnect = useStore(s => s.disconnect);
  const live = useStore(s => s.srcMeter[data!.s] ?? 0);
  return (
    <>
      <BaseEdge id={id} path={path} interactionWidth={24} style={{ stroke: `hsl(${200 + data!.s * 30} 80% 60%)`, strokeWidth: 2 + live * 3 }} />
      <EdgeLabelRenderer>
        <div className="edge-label nodrag nopan" title="Scroll to change the level. Double-click to detach."
          style={{ transform: `translate(-50%,-50%) translate(${lx}px,${ly}px)` }}
          onDoubleClick={() => disconnect(data!.s, data!.k)}
          onWheel={e => setXp(data!.s, data!.k, Math.max(-60, Math.min(12, db - Math.sign(e.deltaY))))}>
          {dbToPct(db)}%
        </div>
      </EdgeLabelRenderer>
    </>
  );
}

/** An output routed to a monitor device (headphones). Any output can feed any number of monitors. */
function MonitorEdge({ id, sourceX, sourceY, targetX, targetY, sourcePosition, targetPosition }: EdgeProps) {
  const [path] = getBezierPath({ sourceX, sourceY, targetX, targetY, sourcePosition, targetPosition });
  return <BaseEdge id={id} path={path} interactionWidth={24} style={{ stroke: "#ff2bd6", strokeWidth: 2, strokeDasharray: "6 4" }} />;
}

/** Where a node's two dots are, in canvas coordinates: the same points finished cables start and end on. */
function dotsOf(n: InternalNode): NodeDots {
  const { x, y } = n.internals.positionAbsolute;
  const into = n.internals.handleBounds?.target?.find(h => h.id === "in");
  const out = n.internals.handleBounds?.source?.find(h => h.id === "out");
  const h = into ?? out;
  return {
    kind: n.id[0] as Kind,
    left: into ? x + into.x : null,
    right: out ? x + out.x + out.width : null,
    y: y + (h ? h.y + h.height / 2 : (n.measured.height ?? 0) / 2),
    center: x + (n.measured.width ?? 0) / 2,
  };
}

/** The cable while it is being dragged: dot to dot, never past the neighbouring column, never looping back. */
function DragLine({ fromNode, toNode, pointer, connectionLineStyle }: ConnectionLineComponentProps) {
  const [tx, ty, zoom] = useFlowStore(s => s.transform);
  const lookup = useFlowStore(s => s.nodeLookup);
  const columns: Partial<Record<Kind, NodeDots>> = {};
  for (const n of lookup.values()) columns[n.id[0] as Kind] ??= dotsOf(n);
  const line = dragLine(dotsOf(fromNode), { x: (pointer.x - tx) / zoom, y: (pointer.y - ty) / zoom }, columns, toNode ? dotsOf(toNode) : null);
  const [path] = getBezierPath({ ...line, sourcePosition: line.sourcePosition as Position, targetPosition: line.targetPosition as Position });
  return <path d={path} fill="none" className="react-flow__connection-path" style={connectionLineStyle} />;
}

const nodeTypes = { port: PortNode };
const edgeTypes = { cable: CableEdge, monitor: MonitorEdge };

function Inner() {
  const { sources, sinks, xp, connect, disconnect } = useStore();
  const [renders, setRenders] = useState<Device[]>([]);
  useEffect(() => { listCatalog().then(c => setRenders(c.renders)).catch(() => { if (!inTauri) setRenders([{ id: "demo-hp", name: "Headphones (Realtek)" }, { id: "demo-spk", name: "Speakers" }]); }); }, [sinks.length]);
  // Monitor devices: the physical outputs (not the virtual cables), plus every one an output is monitored on.
  const monitors = useMemo(() => {
    const list = renders.filter(d => !isVirtual(d.name));
    for (const d of sinks.flatMap(n => n.monitors ?? [])) if (!list.some(x => x.id === d.id)) list.push(d);
    return list;
  }, [renders, sinks]);

  const nodes = useMemo<RFNode<PortData>[]>(() => [
    ...sources.map((n, i) => ({ id: `s${n.id}`, type: "port", position: { x: 40, y: 20 + i * 64 }, draggable: false, data: { side: "src" as const, id: n.id, name: n.name, kind: n.kind } })),
    ...sinks.map((n, i) => ({ id: `k${n.id}`, type: "port", position: { x: 400, y: 20 + i * 64 }, draggable: false, data: { side: "sink" as const, id: n.id, name: n.name, kind: n.kind } })),
    ...monitors.map((d, i) => ({ id: `m${d.id}`, type: "port", position: { x: 760, y: 20 + i * 64 }, draggable: false, data: { side: "mon" as const, id: i, name: d.name, kind: "monitor", sub: sinks.some(n => n.missing?.includes(d.id)) ? "Monitor · not found" : "Monitor", device: d } })),
  ], [sources, sinks, monitors]);
  const edges = useMemo<Edge[]>(() => {
    const cables: Edge[] = Object.keys(xp).filter(k => sinks.some(n => n.id === +k.split(":")[1])).map(k => {
      const [s, t] = k.split(":").map(Number);
      return { id: `e${k}`, source: `s${s}`, sourceHandle: "out", target: `k${t}`, targetHandle: "in", type: "cable", data: { s, k: t } };
    });
    for (const n of sinks) for (const d of n.monitors ?? []) {
      cables.push({ id: `emon${n.id}:${d.id}`, source: `k${n.id}`, sourceHandle: "out", target: `m${d.id}`, targetHandle: "in", type: "monitor", data: { uid: n.uid, dev: d } });
    }
    return cables;
  }, [xp, sinks]);

  const rf = useReactFlow();
  const count = sources.length + sinks.length + monitors.length;
  useEffect(() => { const t = setTimeout(() => rf.fitView({ padding: 0.1, duration: 200 }), 50); return () => clearTimeout(t); }, [count]);

  // A cable can be dragged from anywhere on a node and dropped anywhere on another: work out which two it joins.
  const onConnect = (c: Connection) => {
    const a = c.source ?? "", b = c.target ?? "";
    const pair = (p: string, q: string) => (a.startsWith(p) && b.startsWith(q) ? [a, b] : b.startsWith(p) && a.startsWith(q) ? [b, a] : null);
    const sk = pair("s", "k");
    if (sk) { connect(+sk[0].slice(1), +sk[1].slice(1)); return; }
    const km = pair("k", "m");
    if (km) {
      const sink = sinks.find(n => n.id === +km[0].slice(1));
      const dev = monitors.find(d => `m${d.id}` === km[1]);
      if (sink && dev) addMonitorDevice(sink.uid, dev).catch(e => useStore.setState({ error: String(e) }));
    }
  };
  const detach = (e: Edge) => {
    if (e.type === "monitor") removeMonitorDevice((e.data as any).uid, (e.data as any).dev).catch(err => useStore.setState({ error: String(err) }));
    else disconnect((e.data as any).s, (e.data as any).k);
  };
  return (
    <ReactFlow nodes={nodes} edges={edges} nodeTypes={nodeTypes} edgeTypes={edgeTypes} onConnect={onConnect} connectionLineComponent={DragLine}
      connectionMode={ConnectionMode.Loose} onEdgeDoubleClick={(_, e) => detach(e)}
      onEdgesDelete={es => es.forEach(detach)} zoomOnDoubleClick={false}
      deleteKeyCode={["Backspace", "Delete"]} fitView minZoom={0.2} colorMode="dark" nodesConnectable nodesDraggable={false} edgesFocusable>
      <Background />
    </ReactFlow>
  );
}

export const Canvas = () => <ReactFlowProvider><Inner /></ReactFlowProvider>;
