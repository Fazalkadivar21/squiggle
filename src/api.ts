import { invoke } from "@tauri-apps/api/core";

export type Rule = { from: string; to: string };
export type Settings = {
  hotkey: number;
  language: string;
  accurate: boolean;
  mic: string | null;
  insert: "paste" | "type";
  sounds: boolean;
  idle_pill: boolean;
  remove_fillers: boolean;
  keep_history: boolean;
  autostart: boolean;
  words: string[];
  replacements: Rule[];
  snippets: Rule[];
};
export type Language = { code: string; name: string; file: string };
export type Boot = {
  settings: Settings;
  languages: Language[];
  installed: string[];
  accurate_missing: string | null;
  mics: { id: string; name: string }[];
  hotkey_works: boolean;
};
export type Entry = { id: number; at: number; text: string; words: number; seconds: number; app: string; line: number[] };
export type Stats = { words: number; dictations: number; wpm: number; streak: number };

export const api = {
  boot: () => invoke<Boot>("boot"),
  save: (settings: Settings) => invoke<void>("save", { settings }),
  captureHotkey: () => invoke<number | null>("capture_hotkey"),
  download: (file: string) => invoke<void>("download", { file }),
  history: (query: string, before: number | null) => invoke<Entry[]>("history", { query, before }),
  stats: () => invoke<Stats>("stats"),
  remove: (id: number | null) => invoke<void>("delete", { id }),
  copy: (text: string) => invoke<void>("copy", { text }),
  clipboard: () => invoke<string>("clipboard"),
  dictate: (action: "toggle" | "stop" | "cancel") => invoke<void>("dictate", { action }),
  quit: () => invoke<void>("quit"),
};

const KEYS: Record<number, string> = {
  29: "Left Ctrl", 97: "Right Ctrl", 42: "Left Shift", 54: "Right Shift", 56: "Left Alt", 100: "Right Alt",
  125: "Left Super", 126: "Right Super", 87: "F11", 88: "F12", 110: "Insert", 119: "Pause", 70: "Scroll Lock", 127: "Menu",
};
/** The name of an evdev key code (only those the backend accepts). */
export function keyName(code: number): string {
  if (code >= 59 && code <= 68) return `F${code - 58}`;
  if (code >= 183 && code <= 194) return `F${code - 170}`;
  return KEYS[code] ?? `Key ${code}`;
}
