import type { Language } from "../types/api";

export function formatBytes(bytes: number, lang: Language = "fr"): string {
  const safe = Math.max(0, Number.isFinite(bytes) ? bytes : 0);
  const units =
    lang === "fr"
      ? ["o", "Ko", "Mo", "Go", "To"]
      : ["B", "KB", "MB", "GB", "TB"];
  if (safe < 1024) {
    return `${Math.round(safe)} ${units[0]}`;
  }
  let value = safe;
  let idx = 0;
  while (value >= 1024 && idx < units.length - 1) {
    value /= 1024;
    idx += 1;
  }
  const formatted = value >= 100 ? value.toFixed(0) : value >= 10 ? value.toFixed(1) : value.toFixed(2);
  return `${formatted} ${units[idx]}`;
}

export function formatDateTime(iso: string | null | undefined, lang: Language = "fr"): string {
  if (!iso) return "—";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return new Intl.DateTimeFormat(lang === "fr" ? "fr-FR" : "en-US", {
    dateStyle: "medium",
    timeStyle: "short",
  }).format(d);
}

export function formatDuration(secs: number, lang: Language = "fr"): string {
  const total = Math.max(0, Math.floor(secs));
  const days = Math.floor(total / 86400);
  const hours = Math.floor((total % 86400) / 3600);
  const mins = Math.floor((total % 3600) / 60);
  if (lang === "fr") {
    if (days > 0) return `${days} j ${hours} h`;
    if (hours > 0) return `${hours} h ${mins} min`;
    return `${mins} min`;
  }
  if (days > 0) return `${days}d ${hours}h`;
  if (hours > 0) return `${hours}h ${mins}m`;
  return `${mins}m`;
}

export function fileName(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}
