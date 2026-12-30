// The same handwriting as in the app (src/scribble.ts): a pen going round as it moves right. Quiet is flat, loud is loops.
const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
const points = (w, h, loops, loud, turned = 0) =>
  Array.from({ length: Math.round(loops * 34) + 1 }, (_, i, n = Math.round(loops * 34)) => {
    const t = i / n, a = 2 * Math.PI * (loops * t + turned), r = loud(t) * (h / 2);
    return [t * w - r * 0.62 * Math.sin(a), h / 2 - r * Math.cos(a)];
  });
const d = (p) => p.map(([x, y], i) => `${i ? "L" : "M"}${x.toFixed(1)} ${y.toFixed(1)}`).join("");
const ends = (t, k = 9) => Math.min(1, t * k, (1 - t) * k);
/** Something like speech: phrases with small pauses. */
const speech = (x) => Math.max(0, Math.sin(x * 1.05) * 0.5 + 0.62) * (0.5 + 0.5 * Math.abs(Math.sin(x * 3.7 + Math.sin(x)))) * Math.min(1, Math.max(0.04, (Math.sin(x * 0.55) + 0.95) * 4));

document.querySelector("[data-mark]").setAttribute("d", d(points(44, 20, 3.5, (t) => Math.sin(Math.PI * t) ** 0.7, 0.5)));
document.querySelector("[data-voice]").setAttribute("d", d(points(1000, 120, 26, (t) => speech(t * 17 + 1) * ends(t))).replace(/ (-?[\d.]+)/g, (_, y) => ` ${(+y + 41).toFixed(1)}`));

// --- the key
const key = document.getElementById("key"), path = document.querySelector("#line path"), typed = document.getElementById("typed"), hint = document.getElementById("hint");
const LINES = [
  "Move the standup to ten and tell everyone I'm bringing coffee.",
  "I didn't type this. I tapped a key, talked, and tapped it again.",
  "Rename the config loader, add a test for the empty file, and ship it.",
  "Remind me to water the plants before the weekend.",
];
const loops = innerWidth < 700 ? 12 : 26;
let live = 0, said = 0, offset = 0, last = 0, level = 0;
const rest = (t) => speech(t * 15 + 2) * 0.86 * ends(t);
const draw = (now) => {
  const dt = Math.min(0.05, (now - last) / 1000); last = now; offset += dt * 0.34;
  level += ((live ? 1 : 0) - level) * Math.min(1, dt * 7);
  path.setAttribute("d", d(points(1600, 200, loops, (t) => { const u = ends(t, 14); return (speech((t + offset) * 15 + 2) * 0.95 * (live ? Math.min(1, Math.max(0, (now - live) / 900 - (1 - t) * 1.1 + 0.25)) : 1)) * u; }, (offset * loops) % 1)));
  if (live) requestAnimationFrame(draw);
};
path.setAttribute("d", d(points(1600, 200, loops, rest)));
let timer;
const press = (down) => key.toggleAttribute("data-down", down);
function toggle() {
  if (live) {
    clearTimeout(timer); live = 0;
    typed.textContent = LINES[said++ % LINES.length]; hint.textContent = "That's the whole thing. In the app it works in any window, with your own words.";
    return;
  }
  live = performance.now(); last = live; typed.textContent = ""; hint.textContent = "Listening. Tap again to finish. (This page only pretends, your mic is off.)";
  if (!still) requestAnimationFrame(draw);
  timer = setTimeout(() => { press(true); setTimeout(() => press(false), 120); if (live) toggle(); }, 3600);
}
key.addEventListener("pointerdown", () => press(true));
for (const e of ["pointerup", "pointerleave", "blur"]) key.addEventListener(e, () => press(false));
key.addEventListener("click", toggle);
addEventListener("keydown", (e) => { if (e.code === "ControlRight" && !e.repeat) { press(true); toggle(); } });
addEventListener("keyup", (e) => { if (e.code === "ControlRight") press(false); });

// --- the visitor's own voice
const canvas = document.getElementById("canvas"), c = canvas.getContext("2d"), rec = document.getElementById("rec"), save = document.getElementById("save"), recnote = document.getElementById("recnote");
const SECONDS = 5;
function sheet(values, upto = 1, final) {
  const W = canvas.width, H = canvas.height;
  c.fillStyle = "#2440d8"; c.fillRect(0, 0, W, H);
  const at = (t) => { const x = t * (values.length - 1), i = Math.floor(x); return values.length > 1 ? (values[i] ?? 0) + ((values[i + 1] ?? values[i] ?? 0) - (values[i] ?? 0)) * (x - i) : 0; };
  const all = points(W - 180, 400, 19, (t) => (t <= upto ? at(t / upto) : 0) * ends(t));
  const p = all.slice(0, Math.max(2, Math.ceil(all.length * upto)));
  c.beginPath(); p.forEach(([x, y], i) => c[i ? "lineTo" : "moveTo"](x + 90, y + 150));
  c.strokeStyle = "#e9ff57"; c.lineWidth = 12; c.lineCap = c.lineJoin = "round"; c.stroke();
  if (final) { c.fillStyle = "#fff"; c.font = "700 44px Gabarito, sans-serif"; c.textAlign = "center"; c.fillText(final, W / 2, H - 62); }
}
sheet(Array.from({ length: 40 }, (_, i) => speech((i / 40) * 11 + 4) * 0.95));
rec.addEventListener("click", async () => {
  let stream;
  rec.disabled = true; save.hidden = true;
  try {
    stream = await navigator.mediaDevices.getUserMedia({ audio: true });
  } catch {
    recnote.textContent = "No microphone, so no squiggle. Your browser may have blocked it."; rec.disabled = false;
    return;
  }
  // it only listens: with no output to wait for, it runs even where the speakers don't
  const audio = new AudioContext({ sinkId: { type: "none" } }); void audio.resume();
  const node = audio.createAnalyser(), source = audio.createMediaStreamSource(stream); node.fftSize = 1024; source.connect(node);
  const buf = new Float32Array(node.fftSize), heard = []; let now = 0, top = 0.002; const began = performance.now();
  const step = () => {
    const t = (performance.now() - began) / 1000 / SECONDS;
    node.getFloatTimeDomainData(buf); const rms = Math.sqrt(buf.reduce((s, x) => s + x * x, 0) / buf.length);
    top = Math.max(top, rms); now += (rms - now) * 0.35;
    while (heard.length < Math.min(1, t) * 60) heard.push(now);
    const shown = heard.map((x) => Math.min(1, Math.sqrt(x / top)) ** 1.6);
    if (t < 1) { sheet(shown, Math.max(0.03, t)); rec.textContent = `Talk… ${Math.ceil((1 - t) * SECONDS)}`; requestAnimationFrame(step); return; }
    source.disconnect(); stream.getTracks().forEach((k) => k.stop()); void audio.close();
    rec.textContent = "Again"; rec.disabled = false;
    if (top <= 0.002) { sheet([0, 0]); recnote.textContent = "I heard nothing. Is your microphone muted?"; return; }
    sheet(shown, 1, "my voice, by Squiggle"); save.hidden = false; recnote.textContent = "That's you. The sound is already gone.";
  };
  recnote.textContent = "Say anything."; step();
});
save.addEventListener("click", () => { const a = document.createElement("a"); a.download = "my-squiggle.png"; a.href = canvas.toDataURL("image/png"); a.click(); });

for (const b of document.querySelectorAll("[data-copy]"))
  b.addEventListener("click", async () => {
    try { await navigator.clipboard.writeText(b.parentElement.querySelector("code").textContent); b.textContent = "Copied"; } catch { b.textContent = "Select it instead"; }
    setTimeout(() => (b.textContent = "Copy"), 1800);
  });
