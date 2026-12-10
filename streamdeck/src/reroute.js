import { EventEmitter } from "node:events";
import WebSocket from "ws";

/** Connection to Re-Route's local control API (ws://127.0.0.1:1825, see docs/api.md). Reconnects by itself. */
export class RerouteClient extends EventEmitter {
  constructor(url = "ws://127.0.0.1:1825") {
    super();
    this.url = url;
    this.state = null;
    this.meters = { outputs: {}, channels: {} };
    this.connected = false;
    this.nextId = 1;
    this.pending = new Map();
    this.#connect();
  }

  #connect() {
    const ws = new WebSocket(this.url);
    this.ws = ws;
    ws.on("open", () => {
      this.connected = true;
      this.emit("connection", true);
      this.call("subscribeMeters", { enabled: true }).catch(() => {});
    });
    ws.on("message", data => {
      let m; try { m = JSON.parse(data.toString()); } catch { return; }
      if (m.id !== undefined && this.pending.has(m.id)) {
        const { resolve, reject } = this.pending.get(m.id); this.pending.delete(m.id);
        if (m.error) reject(new Error(m.error.message)); else resolve(m.result);
      } else if (m.method === "stateChanged") { this.state = m.params; this.emit("state", this.state); }
      else if (m.method === "meters") { this.meters = m.params; this.emit("meters", this.meters); }
    });
    const lost = () => {
      if (this.ws !== ws) return;
      this.ws = null;
      if (this.connected) { this.connected = false; this.emit("connection", false); }
      for (const { reject } of this.pending.values()) reject(new Error("Re-Route isn't running"));
      this.pending.clear();
      setTimeout(() => this.#connect(), 2000);
    };
    ws.on("close", lost);
    ws.on("error", () => {}); // "close" follows
  }

  call(method, params) {
    return new Promise((resolve, reject) => {
      if (!this.connected) return reject(new Error("Re-Route isn't running"));
      const id = this.nextId++;
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ jsonrpc: "2.0", id, method, params }));
      setTimeout(() => { if (this.pending.delete(id)) reject(new Error("timed out")); }, 4000);
    });
  }

  /** The output or channel an action points at ({kind, ref}), from the latest state. */
  find(settings) {
    const list = (settings?.kind === "channel" ? this.state?.channels : this.state?.outputs) ?? [];
    return list.find(x => x.uid === settings?.ref) ?? list.find(x => x.name === settings?.ref);
  }
  level(settings, item) {
    return ((settings?.kind === "channel" ? this.meters.channels : this.meters.outputs) ?? {})[item?.id] ?? 0;
  }
}
