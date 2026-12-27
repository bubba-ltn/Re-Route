// The dragged cable runs dot to dot, never past the neighbouring column and never looping back.
import { dragLine, NodeDots } from "../src/dragLine";

const ch: NodeDots = { kind: "s", left: null, right: 190, y: 40, center: 115 };
const out: NodeDots = { kind: "k", left: 400, right: 550, y: 100, center: 475 };
const mon: NodeDots = { kind: "m", left: 760, right: null, y: 160, center: 855 };
const columns = { s: ch, k: out, m: mon };
let bad = 0;
const is = (from: NodeDots, x: number, over: NodeDots | null, sx: number, tx: number, m: string) => {
  const l = dragLine(from, { x, y: 300 }, columns, over);
  // facing ends on the correct sides is what keeps the curve from looping
  const forward = l.sourcePosition === "right" ? l.targetX >= l.sourceX && l.targetPosition === "left" : l.targetX <= l.sourceX && l.targetPosition === "right";
  const good = l.sourceX === sx && l.targetX === tx && forward;
  console.log(`${good ? "ok  " : "FAIL"} drag line: ${m}${good ? "" : ` ${JSON.stringify(l)}`}`);
  if (!good) bad++;
};

is(ch, 300, null, 190, 300, "from a channel it follows the pointer");
is(ch, 900, null, 190, 400, "from a channel it stops at the outputs");
is(ch, -50, null, 190, 190, "from a channel it never goes backwards");
is(mon, 600, null, 760, 600, "from a monitor it leaves leftwards");
is(mon, 0, null, 760, 550, "from a monitor it stops at the outputs");
is(mon, 990, null, 760, 760, "from a monitor it never goes backwards");
is(out, 700, null, 550, 700, "from an output rightwards");
is(out, 2000, null, 550, 760, "from an output it stops at the monitors");
is(out, 250, null, 400, 250, "from an output leftwards");
is(out, -90, null, 400, 190, "from an output it stops at the channels");
is(ch, 470, out, 190, 400, "snaps to an output's left dot");
is(mon, 410, out, 760, 550, "snaps from a monitor to an output's right dot");
is(out, 100, ch, 400, 190, "snaps to a channel");
is(out, 800, mon, 550, 760, "snaps to a monitor");
is(ch, 900, mon, 190, 400, "doesn't snap to a node it can't join");
process.exit(bad ? 1 : 0);
