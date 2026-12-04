import type { Language } from "../types/api";

export interface AccentDef {
  id: string;
  labelKey: string;
  dark: string;
  darkFg: string;
  light: string;
  lightFg: string;
}

export const DEFAULT_ACCENT = 6;

export const ACCENTS: AccentDef[] = [
  { id: "blue", labelKey: "accent.blue", dark: "#8bbdff", darkFg: "#0b1e38", light: "#295fa6", lightFg: "#ffffff" },
  { id: "green", labelKey: "accent.green", dark: "#a2d68f", darkFg: "#11280b", light: "#396828", lightFg: "#ffffff" },
  { id: "orange", labelKey: "accent.orange", dark: "#f3ba80", darkFg: "#2b1605", light: "#954d14", lightFg: "#ffffff" },
  { id: "violet", labelKey: "accent.violet", dark: "#c5abf8", darkFg: "#1e1038", light: "#70499f", lightFg: "#ffffff" },
  { id: "red", labelKey: "accent.red", dark: "#f5a2ad", darkFg: "#310d14", light: "#9f354b", lightFg: "#ffffff" },
  { id: "gray", labelKey: "accent.gray", dark: "#c3cdd2", darkFg: "#111a1e", light: "#4f6069", lightFg: "#ffffff" },
  { id: "mint", labelKey: "accent.mint", dark: "#34d399", darkFg: "#052016", light: "#059669", lightFg: "#ffffff" },
];

function hexToRgba(hex: string, alpha: number): string {
  const clean = hex.replace("#", "");
  const r = parseInt(clean.slice(0, 2), 16);
  const g = parseInt(clean.slice(2, 4), 16);
  const b = parseInt(clean.slice(4, 6), 16);
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}

function hexLuminance(hex: string): number {
  const clean = hex.replace("#", "");
  const r = parseInt(clean.slice(0, 2), 16) / 255;
  const g = parseInt(clean.slice(2, 4), 16) / 255;
  const b = parseInt(clean.slice(4, 6), 16) / 255;
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

export function applyTheme(
  darkMode: boolean,
  accentIndex: number,
  language: Language,
  accentHex?: string | null
) {
  const root = document.documentElement;
  root.classList.toggle("dark", darkMode);
  root.lang = language;

  const customValid = accentHex && /^#[0-9a-fA-F]{6}$/.test(accentHex) ? accentHex : null;
  const def = ACCENTS[accentIndex] ?? ACCENTS[DEFAULT_ACCENT];
  const color = customValid ?? (darkMode ? def.dark : def.light);
  const fg = customValid
    ? hexLuminance(customValid) > 0.45
      ? "#0b1a18"
      : "#ffffff"
    : darkMode
      ? def.darkFg
      : def.lightFg;

  root.style.setProperty("--oc-accent", color);
  root.style.setProperty("--oc-accent-fg", fg);
  root.style.setProperty("--oc-accent-soft", hexToRgba(color, darkMode ? 0.11 : 0.09));
  root.style.setProperty("--oc-accent-border", hexToRgba(color, darkMode ? 0.28 : 0.24));
}
