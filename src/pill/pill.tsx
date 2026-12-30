import { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { listen } from "@tauri-apps/api/event";
import { Check, X } from "lucide-react";
import { api } from "../api";
import { scribble, write } from "../scribble";
import "@fontsource-variable/figtree";
import "./pill.css";

type State = { kind: "hidden" | "idle" | "hold" | "hands-free" | "working" | "note"; text?: string };

function Voice({ level }: { level: React.MutableRefObject<number> }) {
  const path = useRef<SVGPathElement>(null);
  useEffect(() => write(path.current!, 64, 19, 7, level, 1.3), [level]);
  return (
    <svg className="voice" viewBox="-3 -1.5 70 22" aria-hidden>
      <path ref={path} />
    </svg>
  );
}

/** Writing it down: one loop after another. */
const Busy = () => (
  <svg className="voice busy" viewBox="-3 -1.5 70 22" aria-label="Writing">
    <path pathLength={1} d={scribble(64, 12, 7, (t) => Math.min(1, t * 6, (1 - t) * 6))} transform="translate(0 3.5)" />
  </svg>
);

function Pill() {
  const [s, set] = useState<State>({ kind: "hidden" });
  const level = useRef(0);
  useEffect(() => {
    const off = [
      listen<State>("pill", (e) => {
        if (e.payload.kind === "idle" || e.payload.kind === "hidden") level.current = 0;
        set(e.payload);
      }),
      listen<number>("level", (e) => void (level.current = e.payload)),
    ];
    return () => off.forEach((p) => void p.then((f) => f()));
  }, []);

  if (s.kind === "hidden") return null;
  if (s.kind === "idle") return <button className="rest" aria-label="Start dictating" onClick={() => api.dictate("toggle")} />;
  return (
    <div className={`pill ${s.kind}`} role="status">
      {s.kind === "hands-free" && (
        <button className="act" aria-label="Cancel" onClick={() => api.dictate("cancel")}>
          <X size={12} strokeWidth={2.75} />
        </button>
      )}
      {s.kind === "note" ? <span>{s.text}</span> : s.kind === "working" ? <Busy /> : <Voice level={level} />}
      {s.kind === "hands-free" && (
        <button className="act go" aria-label="Finish and insert" onClick={() => api.dictate("stop")}>
          <Check size={12} strokeWidth={3.25} />
        </button>
      )}
    </div>
  );
}

createRoot(document.getElementById("root")!).render(<Pill />);
