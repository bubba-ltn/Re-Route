import streamDeck, { SingletonAction } from "@elgato/streamdeck";
import { RerouteClient } from "./reroute.js";
import { nameImage } from "./image.js";

const rr = new RerouteClient();
const kindOf = s => (s?.kind === "channel" ? "Channel" : "Output");
const stepOf = s => Math.max(1, Math.min(50, Number(s?.step) || 5));
const target = (s, item) => ({ uid: item?.uid ?? s?.ref });

/** Common behaviour: every action re-draws when Re-Route's state or levels change. */
class Base extends SingletonAction {
  constructor() { super(); rr.on("state", () => this.draw()); rr.on("connection", () => this.draw()); }
  cfg = new Map(); // settings per button, kept here so redraws never wait on Stream Deck
  async onWillAppear(ev) { this.cfg.set(ev.action.id, ev.payload.settings); await this.render(ev.action, ev.payload.settings); }
  async onWillDisappear(ev) { this.cfg.delete(ev.action.id); }
  async onDidReceiveSettings(ev) { this.cfg.set(ev.action.id, ev.payload.settings); await this.render(ev.action, ev.payload.settings); }
  async onPropertyInspectorDidAppear() { await sendLists(); }
  draw() { for (const a of this.actions) this.render(a, this.cfg.get(a.id)).catch(() => {}); }
  async render() {}
  async fail(ev, e) { streamDeck.logger.warn(String(e)); await ev.action.showAlert(); }
}

async function sendLists() {
  const st = rr.state;
  await streamDeck.ui.current?.sendToPropertyInspector({ outputs: st?.outputs ?? [], channels: st?.channels ?? [], online: rr.connected });
}

class Volume extends Base {
  manifestId = "com.reroute.streamdeck.volume";
  async render(a, s) {
    const item = rr.find(s), name = item?.name ?? (rr.connected ? "Choose…" : "Re-Route off");
    if (a.isDial()) return a.setFeedback({ title: name }); // the layout (layouts/name.json) shows only the name, large and centred
    return a.setImage(nameImage(name));
  }
  async onKeyDown(ev) { await this.toggle(ev); }
  async onDialDown(ev) { await this.toggle(ev); }
  async onTouchTap(ev) { await this.toggle(ev); }
  async onDialRotate(ev) {
    const s = ev.payload.settings, item = rr.find(s);
    try { await rr.call(`adjust${kindOf(s)}Volume`, { ...target(s, item), delta: ev.payload.ticks * stepOf(s) }); } catch (e) { await this.fail(ev, e); }
  }
  async toggle(ev) {
    const s = ev.payload.settings, item = rr.find(s);
    try { await rr.call(`set${kindOf(s)}Mute`, { ...target(s, item), mute: "toggle" }); } catch (e) { await this.fail(ev, e); }
  }
}

class Step extends Base {
  constructor(sign) { super(); this.sign = sign; }
  async render(a, s) {
    const item = rr.find(s);
    return a.setImage(nameImage(item?.name ?? (rr.connected ? "Choose…" : "Re-Route off")));
  }
  async onKeyDown(ev) {
    const s = ev.payload.settings, item = rr.find(s);
    try { await rr.call(`adjust${kindOf(s)}Volume`, { ...target(s, item), delta: this.sign * stepOf(s) }); } catch (e) { await this.fail(ev, e); }
  }
}
class VolumeUp extends Step { manifestId = "com.reroute.streamdeck.volume-up"; constructor() { super(+1); } }
class VolumeDown extends Step { manifestId = "com.reroute.streamdeck.volume-down"; constructor() { super(-1); } }

class Monitor extends Base {
  manifestId = "com.reroute.streamdeck.monitor";
  async render(a, s) {
    const item = rr.find({ kind: "output", ref: s?.ref });
    return a.setImage(nameImage(item?.name ?? (rr.connected ? "Choose…" : "Re-Route off")));
  }
  async onKeyDown(ev) {
    const s = ev.payload.settings, item = rr.find({ kind: "output", ref: s?.ref });
    try { await rr.call("setMonitorOutput", { output: item?.monitored ? null : (item?.uid ?? s?.ref) }); } catch (e) { await this.fail(ev, e); }
  }
}

streamDeck.actions.registerAction(new Volume());
streamDeck.actions.registerAction(new VolumeUp());
streamDeck.actions.registerAction(new VolumeDown());
streamDeck.actions.registerAction(new Monitor());
rr.on("state", () => sendLists().catch(() => {}));
streamDeck.connect();
