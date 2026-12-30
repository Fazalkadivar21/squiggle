/** Handwriting made of loudness: a pen going round as it moves right (a trochoid). Quiet is a flat line, loud is loops. */
export function scribble(w: number, h: number, loops: number, loud: (t: number) => number, turned = 0): string {
  const steps = Math.round(loops * 34);
  let d = "";
  for (let i = 0; i <= steps; i++) {
    const t = i / steps;
    const a = 2 * Math.PI * (loops * t + turned);
    const r = loud(t) * (h / 2);
    d += `${i ? "L" : "M"}${(t * w - r * 0.62 * Math.sin(a)).toFixed(1)} ${(h / 2 - r * Math.cos(a)).toFixed(1)}`;
  }
  return d;
}

/** Reads evenly spaced values at 0..1, with both ends of the line coming to rest. */
export function along(values: number[]): (t: number) => number {
  return (t) => {
    const x = t * (values.length - 1);
    const i = Math.min(Math.floor(x), values.length - 2);
    const v = values.length > 1 ? values[i] + (values[i + 1] - values[i]) * (x - i) : (values[0] ?? 0);
    return v * Math.min(1, t * 9, (1 - t) * 9);
  };
}

/** Draws the voice into a path as it is written, the newest at the right end. Returns how to stop. */
export function write(path: SVGPathElement, w: number, h: number, loops: number, level: { current: number }, seconds: number): () => void {
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const past: number[] = new Array(48).fill(0); // evenly spaced over `seconds`
  const gap = seconds / (past.length - 1);
  let [frame, last, due, turned, now] = [0, performance.now(), 0, 0, 0];
  const draw = (time: number) => {
    const dt = Math.min((time - last) / 1000, 0.1);
    last = time;
    now += (level.current - now) * Math.min(1, dt * (level.current > now ? 24 : 9));
    due += dt;
    while (due >= gap) {
      due -= gap;
      past.push(now);
      past.shift();
    }
    if (!still) turned += (dt / seconds) * loops;
    const at = along(past);
    const shift = due / seconds;
    path.setAttribute("d", scribble(w, h, loops, (t) => at(Math.min(1, t + shift)) * Math.min(1, (1 - t) * 14), turned % 1));
    frame = requestAnimationFrame(draw);
  };
  frame = requestAnimationFrame(draw);
  return () => cancelAnimationFrame(frame);
}
