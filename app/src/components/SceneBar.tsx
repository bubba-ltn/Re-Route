import { useState } from "react";
import { useStore } from "../store";
import { captureMix, deleteScene, recallScene, renameScene, saveScene, updateScene, useScenes } from "../scenes";

/** Header control for scenes: a button showing the current scene, opening a list to recall, save, update, rename or delete. */
export function SceneBar() {
  const { scenes, active } = useScenes();
  useStore(); // re-render when the mix changes, so "modified" stays right
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const [renaming, setRenaming] = useState<string | null>(null);
  const [rename, setRename] = useState("");

  const cur = scenes.find(s => s.id === active);
  const modified = cur ? JSON.stringify({ channels: cur.channels, mixes: cur.mixes, cables: cur.cables }) !== JSON.stringify(captureMix()) : false;

  const save = () => { saveScene(name); setName(""); };
  return (
    <div className="scenebar">
      <button className={`scenebtn${cur ? " on" : ""}`} title="Scenes: saved mixes you can recall" onClick={() => setOpen(!open)}>
        🎬 {cur ? cur.name : "Scenes"}{modified ? " *" : ""} ▾
      </button>
      {open && (
        <div className="scenepop" onMouseLeave={() => setOpen(false)}>
          {scenes.length === 0 && <p className="mnote">Set your levels and connections, then save them here as a scene. Recall it later, or from a hotkey, Stream Deck or the API.</p>}
          {scenes.map(s => (
            <div key={s.id} className={`sceneitem${s.id === active ? " active" : ""}`}>
              {renaming === s.id
                ? <input autoFocus value={rename} onChange={e => setRename(e.target.value)} onBlur={() => setRenaming(null)}
                    onKeyDown={e => { if (e.key === "Enter") { renameScene(s.id, rename); setRenaming(null); } if (e.key === "Escape") setRenaming(null); }} />
                : <button className="scenename" title="Recall this scene" onClick={() => { recallScene(s.id); setOpen(false); }}>{s.name}{s.id === active && modified ? " *" : ""}</button>}
              <button className="icon" title="Overwrite with the current mix" onClick={() => updateScene(s.id)}>↻</button>
              <button className="icon" title="Rename" onMouseDown={e => e.preventDefault()} onClick={() => { setRenaming(s.id); setRename(s.name); }}>✎</button>
              <button className="icon x" title="Delete scene" style={{ opacity: 1 }} onClick={() => deleteScene(s.id)}>×</button>
            </div>
          ))}
          <div className="scenenew">
            <input placeholder="Save current mix as…" value={name} onChange={e => setName(e.target.value)} onKeyDown={e => { if (e.key === "Enter") save(); }} />
            <button className="primary" onClick={save}>Save</button>
          </div>
        </div>
      )}
    </div>
  );
}
