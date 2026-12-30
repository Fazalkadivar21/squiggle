import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Check, Copy, Mic, Plus, Search, Trash2, X } from "lucide-react";
import { api, keyName, type Boot, type Entry, type Rule, type Settings, type Stats } from "./api";
import { along, scribble, write } from "./scribble";
import "@fontsource-variable/figtree";
import "@fontsource-variable/gabarito";
import "./main.css";

type Ctx = { boot: Boot; s: Settings; save: (change: Partial<Settings>) => Promise<boolean>; reload: () => Promise<void>; say: (m: string) => void };
const App = createContext<Ctx>(null!);
const useApp = () => useContext(App);

const PAGES = { home: "Home", dictionary: "Dictionary", snippets: "Snippets", settings: "Settings" } as const;
type Page = keyof typeof PAGES;

function Root() {
  const [boot, setBoot] = useState<Boot | null>(null);
  const [page, setPage] = useState<Page>("home");
  const [toast, setToast] = useState("");
  const settings = useRef<Settings | null>(null);
  const reload = useCallback(async () => {
    const b = await api.boot();
    settings.current = b.settings;
    setBoot(b);
  }, []);
  useEffect(() => void reload().catch((e) => setToast(String(e))), [reload]);
  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(""), 3200);
    return () => clearTimeout(t);
  }, [toast]);

  const save = async (change: Partial<Settings>) => {
    const next = { ...settings.current!, ...change };
    try {
      await api.save(next);
      settings.current = next;
      setBoot((b) => b && { ...b, settings: next });
      return true;
    } catch (e) {
      setToast(String(e));
      return false;
    }
  };

  if (!boot) return <div className="loading">{toast}</div>;
  return (
    <App.Provider value={{ boot, s: boot.settings, save, reload, say: setToast }}>
      <header data-tauri-drag-region>
        <h1 data-tauri-drag-region>
          <svg viewBox="-4 -3 52 26" aria-hidden><path d={scribble(44, 20, 3.5, (t) => Math.sin(Math.PI * t) ** 0.7, 0.5)} /></svg>
          Squiggle
        </h1>
        <nav style={{ "--at": Object.keys(PAGES).indexOf(page) } as React.CSSProperties}>
          {(Object.keys(PAGES) as Page[]).map((p) => (
            <button key={p} aria-current={page === p ? "page" : undefined} onClick={() => setPage(p)}>{PAGES[p]}</button>
          ))}
        </nav>
        <button className="icon close" aria-label="Close window" onClick={() => void getCurrentWindow().close()}><X size={18} /></button>
      </header>
      <main key={page}>{page === "home" ? <Home /> : page === "dictionary" ? <DictionaryPage /> : page === "snippets" ? <SnippetsPage /> : <SettingsPage />}</main>
      <div className="toast" role="status" data-on={!!toast}>{toast}</div>
    </App.Provider>
  );
}

const day = (at: number) => {
  const d = new Date(at * 1000);
  const ago = Math.round((new Date().setHours(0, 0, 0, 0) - new Date(d).setHours(0, 0, 0, 0)) / 864e5);
  return ago === 0 ? "Today" : ago === 1 ? "Yesterday" : ago < 7 ? d.toLocaleDateString(undefined, { weekday: "long" }) : d.toLocaleDateString(undefined, { day: "numeric", month: "long" });
};
/** "com.example.TextEditor" -> "TextEditor", "kitty" -> "Kitty" */
const appName = (cls: string) => {
  const n = cls.split(".").pop() || cls;
  return n.charAt(0).toUpperCase() + n.slice(1);
};
const REST = Array.from({ length: 40 }, (_, i) => 26 + 20 * Math.sin(i * 0.9) + 22 * Math.sin(i * 0.37 + 1));

/** The blue sheet: the voice, live while dictating, else the last one said. */
function Sheet({ last, stats }: { last?: Entry; stats: Stats | null }) {
  const { s, boot, reload, say } = useApp();
  // what the chosen language still needs before the first dictation, if anything
  const model = boot.languages.find((l) => l.code === s.language)!.file;
  const missing = boot.installed.includes(model) ? null : s.language === "en" && s.accurate ? boot.accurate_missing : model;
  const [progress, setProgress] = useState<number | null>(null);
  useEffect(() => {
    const off = listen<number>("download", (e) => setProgress(e.payload));
    return () => void off.then((f) => f());
  }, []);
  const get = async () => {
    setProgress(0);
    await api.download(missing!).then(reload).catch((e) => say(String(e)));
    setProgress(null);
  };
  const [kind, setKind] = useState("idle");
  const level = useRef(0);
  const path = useRef<SVGPathElement>(null);
  useEffect(() => {
    const off = [
      listen<{ kind: string }>("pill", (e) => setKind(e.payload.kind)),
      listen<number>("level", (e) => void (level.current = e.payload)),
    ];
    return () => off.forEach((p) => void p.then((f) => f()));
  }, []);
  const live = kind === "hold" || kind === "hands-free";
  const quiet = useMemo(() => {
    const line = last?.line.length ? last.line : REST;
    return scribble(1000, 150, 26, along(line.map((v) => (v / 99) * 0.9)));
  }, [last]);
  useEffect(() => {
    if (!live) return void path.current?.setAttribute("d", quiet);
    level.current = 0;
    return write(path.current!, 1000, 150, 26, level, 5);
  }, [live, quiet]);
  const key = <kbd>{keyName(s.hotkey)}</kbd>;
  if (missing)
    return (
      <section className="sheet">
        <div className="say">
          <h2>First, get the voice model</h2>
          <p>{missing === boot.accurate_missing ? "A 730 MB download" : "A 30-40 MB download"}, once. After that Squiggle works offline and your voice stays on this computer.</p>
        </div>
        {progress === null ? <button className="get" onClick={() => void get()}>Download</button> : <progress value={progress} aria-label="Downloading" />}
      </section>
    );
  return (
    <section className="sheet" data-live={live}>
      <div className="say">
        <h2>{live ? "Listening" : kind === "working" ? "Writing it down" : <>Tap {key} and talk</>}</h2>
        <p>{live ? <>Tap {key} again when you're done, or press Esc to throw it away.</> : <>In any app. Tap again to finish, or hold the key while you talk.</>}</p>
      </div>
      <button className="talk" aria-label={live ? "Finish" : "Start dictating"} onClick={() => void api.dictate("toggle")}>{live ? <Check size={26} strokeWidth={2.75} /> : <Mic size={26} strokeWidth={2.25} />}</button>
      <svg className="line" viewBox="-12 -8 1024 166" preserveAspectRatio="none" aria-hidden><path key={live ? "live" : (last?.id ?? 0)} ref={path} pathLength={1} d={live ? undefined : quiet} /></svg>
      {stats && stats.dictations > 0 && (
        <dl>
          <div><dd>{stats.words.toLocaleString()}</dd><dt>{stats.words === 1 ? "word" : "words"}</dt></div>
          <div><dd>{stats.wpm}</dd><dt>a minute</dt></div>
          <div><dd>{stats.streak}</dd><dt>{stats.streak === 1 ? "day" : "days"} running</dt></div>
        </dl>
      )}
      {!boot.hotkey_works && (
        <p className="warn">Squiggle can't read your keyboard, so the key won't work yet. Run <code>sudo usermod -aG input $USER</code>, then log in again.</p>
      )}
    </section>
  );
}

function Home() {
  const { say } = useApp();
  const [query, setQuery] = useState("");
  const [list, setList] = useState<Entry[] | null>(null);
  const [last, setLast] = useState<Entry>();
  const [more, setMore] = useState(false);
  const [stats, setStats] = useState<Stats | null>(null);
  const asked = useRef(0);
  const load = useCallback(async (before: number | null) => {
    const me = ++asked.current;
    try {
      const [rows, st] = await Promise.all([api.history(query, before), api.stats()]);
      if (me !== asked.current) return; // a newer search is on its way
      setList((l) => (before === null ? rows : [...(l ?? []), ...rows]));
      if (before === null && !query) setLast(rows[0]);
      setMore(rows.length === 60);
      setStats(st);
    } catch (e) {
      say(String(e));
    }
  }, [query]); // eslint-disable-line
  useEffect(() => {
    void load(null);
    const off = listen("history", () => void load(null));
    return () => void off.then((f) => f());
  }, [load]);

  const days: [string, Entry[]][] = [];
  for (const e of list ?? []) {
    const d = day(e.at);
    if (days[days.length - 1]?.[0] !== d) days.push([d, []]);
    days[days.length - 1][1].push(e);
  }
  return (
    <>
      <Sheet last={last} stats={stats} />
      {(query || (list && list.length > 3)) && (
        <label className="search"><Search size={17} /><input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search what you've said" /></label>
      )}
      {list?.length === 0 && <p className="empty">{query ? "No dictation has those words." : "What you say shows up here, each with its own squiggle."}</p>}
      {days.map(([name, entries]) => (
        <section className="day" key={name}>
          <h3>{name}</h3>
          <ul>
            {entries.map((e) => (
              <li key={e.id}>
                <svg viewBox="-5 -4 106 32" aria-hidden><path d={e.line.length ? scribble(96, 24, 9, along(e.line.map((v) => v / 99))) : "M0 12H96"} /></svg>
                <div>
                  <p>{e.text}</p>
                  <small>{new Date(e.at * 1000).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })}{e.app && ` in ${appName(e.app)}`}</small>
                </div>
                <span className="tools">
                  <button className="icon" aria-label="Copy" onClick={() => api.copy(e.text).then(() => say("Copied"), (x) => say(String(x)))}><Copy size={16} /></button>
                  <button className="icon" aria-label="Delete" onClick={() => api.remove(e.id).then(() => load(null), (x) => say(String(x)))}><Trash2 size={16} /></button>
                </span>
              </li>
            ))}
          </ul>
        </section>
      ))}
      {more && <button className="btn older" onClick={() => void load(list![list!.length - 1].id)}>Show older</button>}
    </>
  );
}

function DictionaryPage() {
  const { s, save, say } = useApp();
  const [word, setWord] = useState("");
  const add = async () => {
    const w = word.trim();
    if (!w) return;
    if (s.words.some((x) => x.toLowerCase() === w.toLowerCase())) return say(`"${w}" is already there`);
    if (await save({ words: [...s.words, w] })) setWord("");
  };
  return (
    <>
      <section className="card">
      <h2>Words to listen for</h2>
      <p className="lead">Names, products and jargon. Squiggle leans towards these when it isn't sure what it heard.</p>
      <form className="row" onSubmit={(e) => (e.preventDefault(), void add())}>
        <input value={word} onChange={(e) => setWord(e.target.value)} placeholder="Add a word or name" aria-label="Word" />
        <button className="btn main"><Plus size={16} /> Add</button>
      </form>
      <ul className="words">
        {s.words.map((w) => (
          <li key={w}>{w}<button aria-label={`Remove ${w}`} onClick={() => void save({ words: s.words.filter((x) => x !== w) })}><X size={13} /></button></li>
        ))}
      </ul>
      </section>
      <section className="card">
      <h2>Corrections</h2>
      <p className="lead">For words it keeps getting wrong: what it writes, and what you meant.</p>
      <Rules rules={s.replacements} onChange={(replacements) => save({ replacements })} from="It writes" to="You meant" />
      </section>
    </>
  );
}

function SnippetsPage() {
  const { s, save } = useApp();
  return (
    <section className="card">
      <h2>Say little, write a lot</h2>
      <p className="lead">Say the phrase on its own or inside a sentence, and the full text goes in instead.</p>
      <Rules rules={s.snippets} onChange={(snippets) => save({ snippets })} from="When I say" to="Write this" long />
    </section>
  );
}

function Rules({ rules, onChange, from, to, long }: { rules: Rule[]; onChange: (r: Rule[]) => Promise<boolean>; from: string; to: string; long?: boolean }) {
  const { say } = useApp();
  const [a, setA] = useState("");
  const [b, setB] = useState("");
  const add = async () => {
    if (!a.trim() || !b.trim()) return say("Fill in both sides first");
    if (rules.some((r) => r.from.toLowerCase() === a.trim().toLowerCase())) return say(`"${a.trim()}" already has one`);
    if (await onChange([...rules, { from: a.trim(), to: b.trim() }])) (setA(""), setB(""));
  };
  return (
    <>
      <form className="rule new" onSubmit={(e) => (e.preventDefault(), void add())}>
        <label>{from}<input value={a} onChange={(e) => setA(e.target.value)} /></label>
        <label>{to}{long ? <textarea rows={3} value={b} onChange={(e) => setB(e.target.value)} /> : <input value={b} onChange={(e) => setB(e.target.value)} />}</label>
        <button className="btn main"><Plus size={16} /> Add</button>
      </form>
      <ul className="rules">
        {rules.map((r) => (
          <li className="rule" key={r.from}>
            <span>{r.from}</span><span className="to">{r.to}</span>
            <button className="icon" aria-label={`Remove ${r.from}`} onClick={() => void onChange(rules.filter((x) => x !== r))}><Trash2 size={16} /></button>
          </li>
        ))}
      </ul>
    </>
  );
}

function Row({ name, note, children }: { name: string; note?: ReactNode; children: ReactNode }) {
  return <div className="setting"><div><b>{name}</b>{note && <small>{note}</small>}</div>{children}</div>;
}

function Toggle({ k, name, note }: { k: "sounds" | "idle_pill" | "remove_fillers" | "keep_history" | "autostart"; name: string; note?: string }) {
  const { s, save } = useApp();
  return <Row name={name} note={note}><button className="switch" role="switch" aria-checked={s[k]} aria-label={name} onClick={() => void save({ [k]: !s[k] })} /></Row>;
}

function SettingsPage() {
  const { boot, s, save, reload, say } = useApp();
  const [waiting, setWaiting] = useState(false);
  const [progress, setProgress] = useState<number | null>(null);
  const [sure, setSure] = useState(false);
  useEffect(() => {
    const off = listen<number>("download", (e) => setProgress(e.payload));
    return () => void off.then((f) => f());
  }, []);

  const pickKey = async () => {
    setWaiting(true);
    const code = await api.captureHotkey().catch(() => null);
    setWaiting(false);
    if (code !== null) await save({ hotkey: code });
  };
  const accurate = s.accurate && !boot.accurate_missing;
  const pickAccurate = async () => {
    try {
      if (!accurate && boot.accurate_missing) {
        setProgress(0);
        await api.download(boot.accurate_missing);
        await reload();
      }
      await save({ accurate: !accurate });
    } catch (e) {
      say(String(e));
    } finally {
      setProgress(null);
    }
  };
  const pickLanguage = async (code: string) => {
    const file = boot.languages.find((l) => l.code === code)!.file;
    try {
      if (!boot.installed.includes(file)) {
        setProgress(0);
        await api.download(file);
        await reload();
      }
      await save({ language: code });
    } catch (e) {
      say(String(e));
    } finally {
      setProgress(null);
    }
  };
  return (
    <>
      <section className="card">
      <h2>Talking</h2>
      <Row name="Dictation key" note="Tap to start and tap to finish, or hold while you talk. A modifier or a function key.">
        <button className="btn key" onClick={() => void pickKey()} disabled={waiting}>{waiting ? "Press a key…" : keyName(s.hotkey)}</button>
      </Row>
      <Row name="Language" note={progress === null ? "Each language is a 30–40 MB download, once." : <progress value={progress} />}>
        <select value={s.language} disabled={progress !== null} onChange={(e) => void pickLanguage(e.target.value)}>
          {boot.languages.map((l) => <option key={l.code} value={l.code}>{l.name}{boot.installed.includes(l.file) ? "" : " ↓"}</option>)}
        </select>
      </Row>
      {s.language === "en" && (
        <Row name="High accuracy" note={`Far fewer mistakes, especially on a laptop mic.${boot.accurate_missing ? " A 730 MB download, once." : ""}`}>
          <button className="switch" role="switch" aria-checked={accurate} aria-label="High accuracy" disabled={progress !== null} onClick={() => void pickAccurate()} />
        </Row>
      )}
      <Row name="Microphone">
        <select value={s.mic ?? ""} onChange={(e) => void save({ mic: e.target.value || null })}>
          <option value="">System default</option>
          {s.mic && !boot.mics.some((m) => m.id === s.mic) && <option value={s.mic}>{s.mic} (unplugged)</option>}
          {boot.mics.map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
        </select>
      </Row>
      </section>
      <section className="card">
      <h2>Writing</h2>
      <Row name="Insert text by" note="Pasting is instant and puts your clipboard back. Typing suits apps where pasting doesn't work.">
        <select value={s.insert} onChange={(e) => void save({ insert: e.target.value as Settings["insert"] })}>
          <option value="paste">Pasting</option>
          <option value="type">Typing</option>
        </select>
      </Row>
      <Toggle k="remove_fillers" name="Drop filler words" note="Leaves out um, uh and erm. English only." />
      </section>
      <section className="card">
      <h2>The rest</h2>
      <Toggle k="idle_pill" name="Show a tab between dictations" note="A small bar at the bottom edge that starts hands-free when clicked. Off, nothing shows until you talk." />
      <Toggle k="sounds" name="Start and stop sounds" />
      <Toggle k="autostart" name="Start at login" />
      <Toggle k="keep_history" name="Keep history" note="Stored only on this computer. Audio is never saved." />
      <Row name="Clear history" note="Deletes everything you've dictated so far.">
        <button className="btn danger" onBlur={() => setSure(false)} onClick={() => (sure ? void api.remove(null).then(() => (setSure(false), say("History cleared")), (e) => say(String(e))) : setSure(true))}>{sure ? "Yes, delete it all" : "Clear"}</button>
      </Row>
      <Row name="Quit Squiggle" note="Closing the window leaves it running."><button className="btn" onClick={() => void api.quit()}>Quit</button></Row>
      </section>
    </>
  );
}

// WebKitGTK leaves Ctrl+V dead under some compositors, so paste here ourselves
addEventListener("keydown", (e) => {
  const field = document.activeElement;
  const paste = (e.ctrlKey && !e.altKey && e.key.toLowerCase() === "v") || (e.shiftKey && e.key === "Insert");
  if (!paste || !(field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement)) return;
  e.preventDefault();
  void api.clipboard().then((text) => {
    if (text && document.activeElement === field) document.execCommand("insertText", false, field instanceof HTMLInputElement ? text.replace(/\s*\n\s*/g, " ") : text);
  });
});

createRoot(document.getElementById("root")!).render(<Root />);
