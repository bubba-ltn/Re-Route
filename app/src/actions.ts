import { createChannel, createInput, createMix, inTauri, setChannelMembers, setMixDevice } from "./engine";
import { Device, Member, Node, useStore, uuid } from "./store";

export const DEFAULT_CHANNELS = ["System", "Browser", "Stream", "Music", "Game", "AUX"];

let demoId = 100;

/** Push a channel's member list to the engine (creating capture inputs as needed). */
export async function syncMembers(id: number): Promise<void> {
  const st = useStore.getState();
  const node = st.sources.find(n => n.id === id);
  if (!node || !inTauri) return;
  const inputs: number[] = [];
  const members = [...(node.members ?? [])];
  for (let i = 0; i < members.length; i++) {
    const m = members[i];
    if (m.type !== "input" || m.missing) continue;
    const inputId = await createInput(m.kind, m.key, m.pid ?? 0);
    inputs.push(inputId);
    if (m.inputId !== inputId) members[i] = { ...m, inputId };
  }
  const channels = members.flatMap(m => (m.type === "channel" ? st.sources.filter(n => n.uid === m.uid).map(n => n.id) : []));
  await setChannelMembers(id, inputs, channels);
  st.patchNode("source", id, { members });
}

/** Create a virtual channel (a strip that mixes whatever you put in it). */
export async function newChannel(name: string, members: Member[] = [], uid: string = uuid()): Promise<Node> {
  const id = inTauri ? await createChannel() : demoId++;
  const node: Node = { id, uid, name, kind: "channel", members };
  useStore.getState().addSource(node);
  if (members.length) await syncMembers(id);
  return node;
}

/** Replace a channel's members. */
export async function setMembers(id: number, members: Member[]) {
  const prev = useStore.getState().sources.find(n => n.id === id)?.members;
  useStore.getState().patchNode("source", id, { members });
  try { await syncMembers(id); }
  catch (e) { useStore.getState().patchNode("source", id, { members: prev ?? [] }); throw e; }
}

/** Create an output. With no device it is virtual-only (mixed and metered, plays nowhere yet). */
export async function newMix(name: string, device: Device | null, uid: string = uuid(), engineBind = true): Promise<Node> {
  const id = inTauri ? await createMix(engineBind ? device?.id ?? null : null) : demoId++;
  const node: Node = { id, uid, name, kind: "mix", device };
  useStore.getState().addSink(node);
  return node;
}

/** Point an existing output at a device (or none = virtual only). */
export async function changeMixDevice(id: number, device: Device | null) {
  if (inTauri) await setMixDevice(id, device?.id ?? null);
  useStore.getState().patchNode("sink", id, { device, missing: false });
}

/** Add any of the default channels (System, Browser, Stream, Music, Game, AUX) that aren't there yet. */
export async function addDefaultChannels() {
  const have = new Set(useStore.getState().sources.map(n => n.name.toLowerCase()));
  for (const name of DEFAULT_CHANNELS) if (!have.has(name.toLowerCase())) await newChannel(name);
}

/** Channels that may be added to `id` without creating a loop (not itself, nothing that contains it). */
export function eligibleChannels(id: number): Node[] {
  const { sources } = useStore.getState();
  const me = sources.find(n => n.id === id);
  if (!me) return [];
  const byUid = new Map(sources.map(n => [n.uid, n]));
  const contains = (n: Node, target: string, seen = new Set<string>()): boolean => {
    if (n.uid === target) return true;
    if (seen.has(n.uid)) return false;
    seen.add(n.uid);
    return (n.members ?? []).some(m => m.type === "channel" && byUid.get(m.uid) && contains(byUid.get(m.uid)!, target, seen));
  };
  return sources.filter(n => n.id !== id && !contains(n, me.uid));
}
