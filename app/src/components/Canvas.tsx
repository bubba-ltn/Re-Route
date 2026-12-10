import { dbToPct } from "../levels";
import { useEffect, useMemo } from "react";
import {
  BaseEdge, Background, Connection, Edge, EdgeLabelRenderer, EdgeProps, getBezierPath, Handle,
  Node as RFNode, NodeProps, Position, ReactFlow, ReactFlowProvider, useReactFlow,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { key, useStore } from "../store";
import { Meter } from "./Meter";

type PortData = { side: "src" | "sink"; id: number; name: string; kind: string };

function PortNode({ data }: NodeProps<RFNode<PortData>>) {
  const level = useStore(s => (data.side === "src" ? s.srcMeter[data.id] : s.sinkMeter[data.id]) ?? 0);
  return (
    <div className={`port ${data.side} ${data.kind}`}>
      <div className="pname">{data.name}</div>
      <Meter level={level} />
      <Handle type={data.side === "src" ? "source" : "target"} position={data.side === "src" ? Position.Right : Position.Left} />
    </div>
  );
}

function CableEdge({ id, sourceX, sourceY, targetX, targetY, sourcePosition, targetPosition, data }: EdgeProps<Edge<{ s: number; k: number }>>) {
  const [path, lx, ly] = getBezierPath({ sourceX, sourceY, targetX, targetY, sourcePosition, targetPosition });
  const db = useStore(s => s.xp[key(data!.s, data!.k)] ?? 0);
  const setXp = useStore(s => s.setXp);
  const live = useStore(s => s.srcMeter[data!.s] ?? 0);
  return (
    <>
      <BaseEdge id={id} path={path} style={{ stroke: `hsl(${200 + data!.s * 30} 80% 60%)`, strokeWidth: 2 + live * 3 }} />
      <EdgeLabelRenderer>
        <div className="edge-label nodrag nopan" style={{ transform: `translate(-50%,-50%) translate(${lx}px,${ly}px)` }}
          onWheel={e => setXp(data!.s, data!.k, Math.max(-60, Math.min(12, db - Math.sign(e.deltaY))))}>
          {dbToPct(db)}%
        </div>
      </EdgeLabelRenderer>
    </>
  );
}

const nodeTypes = { port: PortNode };
const edgeTypes = { cable: CableEdge };

function Inner() {
  const { sources, sinks, xp, connect, disconnect } = useStore();
  const nodes = useMemo<RFNode<PortData>[]>(() => [
    ...sources.map((n, i) => ({ id: `s${n.id}`, type: "port", position: { x: 40, y: 20 + i * 64 }, draggable: true, data: { side: "src" as const, id: n.id, name: n.name, kind: n.kind } })),
    ...sinks.map((n, i) => ({ id: `k${n.id}`, type: "port", position: { x: 620, y: 20 + i * 64 }, draggable: true, data: { side: "sink" as const, id: n.id, name: n.name, kind: n.kind } })),
  ], [sources, sinks]);
  const edges = useMemo<Edge[]>(() => Object.keys(xp).filter(k => sinks.some(n => n.id === +k.split(":")[1])).map(k => {
    const [s, t] = k.split(":").map(Number);
    return { id: `e${k}`, source: `s${s}`, target: `k${t}`, type: "cable", data: { s, k: t } };
  }), [xp, sinks]);

  const rf = useReactFlow();
  const count = sources.length + sinks.length;
  useEffect(() => { const t = setTimeout(() => rf.fitView({ padding: 0.1, duration: 200 }), 50); return () => clearTimeout(t); }, [count]);

  const onConnect = (c: Connection) => {
    if (c.source?.startsWith("s") && c.target?.startsWith("k")) connect(+c.source.slice(1), +c.target.slice(1));
  };
  return (
    <ReactFlow nodes={nodes} edges={edges} nodeTypes={nodeTypes} edgeTypes={edgeTypes} onConnect={onConnect}
      onEdgesDelete={es => es.forEach(e => disconnect((e.data as any).s, (e.data as any).k))}
      deleteKeyCode={["Backspace", "Delete"]} fitView minZoom={0.2} colorMode="dark" nodesConnectable edgesFocusable>
      <Background />
    </ReactFlow>
  );
}

export const Canvas = () => <ReactFlowProvider><Inner /></ReactFlowProvider>;
