// Geometry of the cable being dragged on the Cables page. The columns are, left to right: channels (s), outputs (k), monitors (m).

export type Kind = "s" | "k" | "m";
/** A node's dots: the x of its left and right dot (null when it has none), their shared y, and the node's middle. */
export interface NodeDots { kind: Kind; left: number | null; right: number | null; y: number; center: number }
export type Side = "left" | "right";
export interface Line { sourceX: number; sourceY: number; targetX: number; targetY: number; sourcePosition: Side; targetPosition: Side }

const clamp = (v: number, lo: number, hi: number) => Math.min(Math.max(v, lo), hi);

/** The line from a dot of `from` towards the pointer. `columns` is any one node of each column (their dots share an x);
 *  `over` is the node under the pointer, if any: when it can be connected the line ends on its facing dot. */
export function dragLine(from: NodeDots, pointer: { x: number; y: number }, columns: Partial<Record<Kind, NodeDots>>, over: NodeDots | null): Line {
  const pair = over ? from.kind + over.kind : "";
  const snap = over && ["sk", "ks", "km", "mk"].includes(pair) ? over : null;
  // which way the cable leaves: channels only go right, monitors only left, outputs towards the target or the pointer
  const rightward = from.kind === "s" || (from.kind === "k" && (snap ? snap.kind === "m" : pointer.x >= from.center));
  const sx = (rightward ? from.right : from.left) ?? from.center;
  // no further than the neighbouring column's facing dot (nowhere sideways if that column is empty)
  const next = from.kind === "k" ? columns[rightward ? "m" : "s"] : columns.k;
  const limit = (rightward ? next?.left : next?.right) ?? sx;
  const tx = snap ? (rightward ? snap.left : snap.right) ?? limit : rightward ? clamp(pointer.x, sx, limit) : clamp(pointer.x, limit, sx);
  return {
    sourceX: sx, sourceY: from.y,
    targetX: tx, targetY: snap ? snap.y : pointer.y,
    // bezier ends that face each other never loop
    sourcePosition: rightward ? "right" : "left",
    targetPosition: rightward ? "left" : "right",
  };
}
