import { useState } from "react";
import { Check, FolderPlus, Trash2, CalendarClock, Shield, ArrowUpCircle } from "lucide-react";
import type { AppPreferences, Language, ScheduleStatusDto } from "../types/api";
import { tr } from "../lib/i18n";
import { ACCENTS } from "../lib/theme";
import { formatDateTime } from "../lib/format";
import { api, pickFolder } from "../lib/tauri";
import { ConfirmActionModal } from "../components/ConfirmActionModal";

interface SettingsViewProps {
  prefs: AppPreferences;
  scheduleStatus: ScheduleStatusDto;
  onChangePrefs: (next: AppPreferences) => void;
  onUpdateScheduleStatus: (status: ScheduleStatusDto) => void;
  onToast: (msg: string, kind?: "info" | "success" | "error") => void;
}

const DAY_KEYS = [
  "settings.mon",
  "settings.tue",
  "settings.wed",
  "settings.thu",
  "settings.fri",
  "settings.sat",
  "settings.sun",
] as const;

export function SettingsView({
  prefs,
  scheduleStatus,
  onChangePrefs,
  onUpdateScheduleStatus,
  onToast,
}: SettingsViewProps) {
  const lang: Language = prefs.language;
  const [newExclusion, setNewExclusion] = useState("");
  const [confirmReplaceOpen, setConfirmReplaceOpen] = useState(false);

  async function addExclusion(path: string) {
    const trimmed = path.trim();
    if (!trimmed) return;
    try {
      const updated = await api.exclusionsAdd(trimmed);
      onChangePrefs({ ...prefs, exclusions: updated });
      setNewExclusion("");
    } catch (err) {
      onToast(String(err), "error");
    }
  }

  async function removeExclusion(path: string) {
    try {
      const updated = await api.exclusionsRemove(path);
      onChangePrefs({ ...prefs, exclusions: updated });
    } catch (err) {
      onToast(String(err), "error");
    }
  }

  async function saveSchedule(confirmReplace: boolean) {
    setConfirmReplaceOpen(false);
    try {
      const status = await api.scheduleSave(prefs.schedule, confirmReplace);
      onUpdateScheduleStatus(status);
      onToast(tr(lang, "common.success"), "success");
    } catch (err) {
      const msg = String(err);
      if (msg.includes("TASK_EXISTS")) {
        setConfirmReplaceOpen(true);
      } else {
        onToast(msg, "error");
      }
    }
  }

  return (
    <div className="space-y-4 oc-animate-in">
      <div>
        <h1 className="text-[19px] font-semibold tracking-[-0.015em]">
          {tr(lang, "settings.title")}
        </h1>
        <p className="text-xs mt-0.5" style={{ color: "var(--oc-text-muted)" }}>
          {tr(lang, "settings.subtitle")}
        </p>
      </div>

      <div className="grid grid-cols-1 lg:grid-cols-2 gap-4 items-start">
        {/* Left Column: Appearance, Threshold, Exclusions */}
        <div className="space-y-4">
          <div className="oc-card p-5 space-y-4">
            <h2 className="font-semibold text-[13px]">{tr(lang, "settings.appearance")}</h2>

            {/* Light / Dark Visual Preview Cards */}
            <div className="grid grid-cols-2 gap-3">
              {(
                [
                  { dark: false, label: "theme.light", bg: "#f5f6f7", side: "#ffffff", bar: "#d9dde3" },
                  { dark: true, label: "theme.dark", bg: "#0c0d0f", side: "#15171b", bar: "#272b33" },
                ] as const
              ).map((opt) => {
                const selected = prefs.dark_mode === opt.dark;
                return (
                  <button
                    key={opt.label}
                    type="button"
                    onClick={() => onChangePrefs({ ...prefs, dark_mode: opt.dark })}
                    className="p-3 rounded-lg border text-left cursor-pointer transition-colors"
                    style={{
                      backgroundColor: selected ? "var(--oc-active-row)" : "var(--oc-card-elevated)",
                      borderColor: selected ? "var(--oc-border-strong)" : "var(--oc-border)",
                    }}
                  >
                    <div
                      className="h-10 rounded-md p-1.5 flex gap-1.5 mb-2 border"
                      style={{ backgroundColor: opt.bg, borderColor: opt.bar }}
                    >
                      <div className="w-4 rounded-[3px]" style={{ backgroundColor: opt.side }} />
                      <div className="flex-1 space-y-1">
                        <div className="h-2 w-10 rounded-[3px]" style={{ backgroundColor: "var(--oc-accent)" }} />
                        <div className="h-1.5 w-full rounded-[3px]" style={{ backgroundColor: opt.bar }} />
                      </div>
                    </div>
                    <div className="text-xs font-medium">{tr(lang, opt.label)}</div>
                  </button>
                );
              })}
            </div>

            {/* 7 Accent Swatches + Custom Hex */}
            <div className="space-y-2.5">
              <div className="text-xs font-medium" style={{ color: "var(--oc-text-muted)" }}>
                {tr(lang, "settings.accent")}
              </div>
              <div className="flex flex-wrap items-center gap-2.5">
                {ACCENTS.map((acc, idx) => {
                  const color = prefs.dark_mode ? acc.dark : acc.light;
                  const active = !prefs.accent_hex && prefs.accent === idx;
                  return (
                    <button
                      key={acc.id}
                      type="button"
                      title={tr(lang, acc.labelKey)}
                      onClick={() => onChangePrefs({ ...prefs, accent: idx, accent_hex: null })}
                      className="w-7 h-7 rounded-full flex items-center justify-center cursor-pointer transition-transform hover:scale-105"
                      style={{
                        backgroundColor: color,
                        boxShadow: active ? `0 0 0 2px var(--oc-card), 0 0 0 4px ${color}` : undefined,
                      }}
                    >
                      {active && (
                        <Check
                          className="w-3.5 h-3.5"
                          style={{ color: prefs.dark_mode ? acc.darkFg : acc.lightFg }}
                        />
                      )}
                    </button>
                  );
                })}

                <div
                  className="flex items-center gap-2 ml-2 pl-3 border-l"
                  style={{ borderColor: "var(--oc-border)" }}
                >
                  <input
                    type="color"
                    title={tr(lang, "accent.custom")}
                    value={
                      prefs.accent_hex ??
                      (prefs.dark_mode ? ACCENTS[prefs.accent]?.dark : ACCENTS[prefs.accent]?.light) ??
                      "#34d399"
                    }
                    onChange={(e) => onChangePrefs({ ...prefs, accent_hex: e.target.value })}
                    className="w-7 h-7 rounded-[6px] border cursor-pointer bg-transparent p-0.5"
                    style={{ borderColor: "var(--oc-border)" }}
                  />
                  <input
                    value={prefs.accent_hex ?? ""}
                    onChange={(e) => {
                      const v = e.target.value.trim();
                      if (v === "") {
                        onChangePrefs({ ...prefs, accent_hex: null });
                      } else if (/^#?[0-9a-fA-F]{0,6}$/.test(v)) {
                        const normalized = v.startsWith("#") ? v : `#${v}`;
                        onChangePrefs({ ...prefs, accent_hex: normalized });
                      }
                    }}
                    placeholder="#34d399"
                    className="w-24 h-7 px-2 rounded-[6px] text-xs font-mono border outline-none"
                    style={{ backgroundColor: "var(--oc-input)", borderColor: "var(--oc-border)" }}
                  />
                  {prefs.accent_hex && (
                    <button
                      type="button"
                      onClick={() => onChangePrefs({ ...prefs, accent_hex: null })}
                      className="text-[11px] font-medium hover:underline cursor-pointer"
                      style={{ color: "var(--oc-text-muted)" }}
                    >
                      {tr(lang, "accent.reset")}
                    </button>
                  )}
                </div>
              </div>
            </div>

            {/* Language */}
            <div className="space-y-2 pt-3 border-t" style={{ borderColor: "var(--oc-border)" }}>
              <div className="text-xs font-medium" style={{ color: "var(--oc-text-muted)" }}>
                {tr(lang, "settings.language")}
              </div>
              <div
                className="inline-flex p-0.5 rounded-lg border"
                style={{ borderColor: "var(--oc-border)", backgroundColor: "var(--oc-input)" }}
              >
                {(["fr", "en"] as const).map((l) => (
                  <button
                    key={l}
                    type="button"
                    onClick={() => onChangePrefs({ ...prefs, language: l })}
                    className="px-3 py-1 rounded-[6px] text-xs font-medium cursor-pointer"
                    style={{
                      backgroundColor: prefs.language === l ? "var(--oc-active-row)" : "transparent",
                      color: prefs.language === l ? "var(--oc-text)" : "var(--oc-text-muted)",
                    }}
                  >
                    {l === "fr" ? "Français" : "English"}
                  </button>
                ))}
              </div>
            </div>
          </div>

          {/* Low Space Threshold */}
          <div className="oc-card p-5 space-y-2.5">
            <div className="flex items-center justify-between">
              <span className="font-semibold text-[13px]">{tr(lang, "settings.low_space")}</span>
              <span
                className="px-2 py-0.5 rounded-[5px] text-xs font-mono font-medium tabular-nums"
                style={{ backgroundColor: "var(--oc-input)" }}
              >
                {prefs.low_space_threshold} %
              </span>
            </div>
            <input
              type="range"
              min={5}
              max={25}
              value={prefs.low_space_threshold}
              onChange={(e) =>
                onChangePrefs({ ...prefs, low_space_threshold: Number(e.target.value) })
              }
              className="w-full accent-[var(--oc-accent)] cursor-pointer"
            />
            <p className="text-xs" style={{ color: "var(--oc-text-muted)" }}>
              {tr(lang, "settings.low_space_hint", { pct: prefs.low_space_threshold })}
            </p>
          </div>

          {/* Exclusions */}
          <div className="oc-card p-5 space-y-3">
            <div className="flex items-center gap-2">
              <Shield className="w-4 h-4" style={{ color: "var(--oc-accent)" }} />
              <h2 className="font-semibold text-[13px]">{tr(lang, "settings.exclusions")}</h2>
            </div>

            <div className="flex gap-2">
              <input
                value={newExclusion}
                onChange={(e) => setNewExclusion(e.target.value)}
                placeholder="C:\..."
                className="flex-1 h-8 px-3 rounded-[7px] text-xs font-mono border outline-none"
                style={{ backgroundColor: "var(--oc-input)", borderColor: "var(--oc-border)" }}
              />
              <button
                type="button"
                onClick={() =>
                  pickFolder(tr(lang, "settings.exclusions"))
                    .then((dir) => dir && void addExclusion(dir))
                    .catch(() => {})
                }
                className="oc-btn-secondary h-8 px-3 text-xs flex items-center gap-1.5 cursor-pointer"
              >
                <FolderPlus className="w-3.5 h-3.5" />
                {tr(lang, "common.browse")}
              </button>
              <button
                type="button"
                onClick={() => void addExclusion(newExclusion)}
                className="oc-btn-primary h-8 px-3 text-xs cursor-pointer"
              >
                +
              </button>
            </div>

            {prefs.exclusions.length === 0 ? (
              <p className="text-xs" style={{ color: "var(--oc-text-muted)" }}>
                {tr(lang, "settings.no_exclusions")}
              </p>
            ) : (
              <div
                className="rounded-lg border divide-y max-h-40 overflow-y-auto"
                style={{ borderColor: "var(--oc-border)" }}
              >
                {prefs.exclusions.map((ex) => (
                  <div
                    key={ex}
                    className="px-3 py-1.5 flex items-center justify-between gap-2 text-xs oc-row-hover"
                    style={{ backgroundColor: "var(--oc-input)", borderColor: "var(--oc-border)" }}
                  >
                    <span className="font-mono truncate">{ex}</span>
                    <button
                      type="button"
                      onClick={() => void removeExclusion(ex)}
                      className="p-1 rounded-[5px] oc-row-hover cursor-pointer"
                      style={{ color: "var(--oc-text-muted)" }}
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>

        {/* Right Column: Scheduled Cleaning */}
        <div className="oc-card p-5 space-y-4">
          <div className="flex items-center gap-2">
            <CalendarClock className="w-4 h-4" style={{ color: "var(--oc-accent)" }} />
            <h2 className="font-semibold text-[13px]">{tr(lang, "settings.schedule")}</h2>
          </div>

          <label className="flex items-center gap-2.5 text-xs font-medium cursor-pointer">
            <input
              type="checkbox"
              checked={prefs.schedule.enabled}
              onChange={(e) =>
                onChangePrefs({
                  ...prefs,
                  schedule: { ...prefs.schedule, enabled: e.target.checked },
                })
              }
              className="accent-[var(--oc-accent)]"
            />
            <span>{tr(lang, "settings.schedule_enable")}</span>
          </label>

          <div className="flex items-center gap-3 text-xs">
            <span className="w-16" style={{ color: "var(--oc-text-muted)" }}>
              {tr(lang, "settings.schedule_time")}
            </span>
            <input
              type="time"
              value={prefs.schedule.time}
              onChange={(e) =>
                onChangePrefs({
                  ...prefs,
                  schedule: { ...prefs.schedule, time: e.target.value },
                })
              }
              className="h-8 px-3 rounded-[7px] border font-mono outline-none"
              style={{ backgroundColor: "var(--oc-input)", borderColor: "var(--oc-border)" }}
            />
          </div>

          <div className="space-y-1.5">
            <div className="text-xs" style={{ color: "var(--oc-text-muted)" }}>
              {tr(lang, "settings.schedule_days")}
            </div>
            <div className="flex flex-wrap gap-1.5">
              {DAY_KEYS.map((key, idx) => {
                const active = prefs.schedule.days[idx];
                return (
                  <button
                    key={key}
                    type="button"
                    onClick={() => {
                      const days = [...prefs.schedule.days] as [
                        boolean,
                        boolean,
                        boolean,
                        boolean,
                        boolean,
                        boolean,
                        boolean,
                      ];
                      days[idx] = !days[idx];
                      onChangePrefs({ ...prefs, schedule: { ...prefs.schedule, days } });
                    }}
                    className="w-8 h-8 rounded-[7px] text-xs font-medium cursor-pointer transition-colors border"
                    style={{
                      backgroundColor: active ? "var(--oc-active-row)" : "var(--oc-input)",
                      color: active ? "var(--oc-text)" : "var(--oc-text-muted)",
                      borderColor: active ? "var(--oc-accent)" : "var(--oc-border)",
                    }}
                  >
                    {tr(lang, key)}
                  </button>
                );
              })}
            </div>
          </div>

          <label className="flex items-center gap-2.5 text-xs cursor-pointer">
            <input
              type="checkbox"
              checked={prefs.schedule.backup}
              onChange={(e) =>
                onChangePrefs({
                  ...prefs,
                  schedule: { ...prefs.schedule, backup: e.target.checked },
                })
              }
              className="accent-[var(--oc-accent)]"
            />
            <span>{tr(lang, "settings.backup_choice")}</span>
          </label>

          <p className="text-xs leading-relaxed" style={{ color: "var(--oc-text-muted)" }}>
            {tr(lang, "settings.schedule_low_risk")}
          </p>

          {scheduleStatus.task_exists && (
            <p className="text-xs" style={{ color: "var(--oc-warn)" }}>
              {tr(lang, "settings.schedule_task_exists")}
            </p>
          )}

          {scheduleStatus.next_run && (
            <div className="text-xs font-mono" style={{ color: "var(--oc-text-muted)" }}>
              {tr(lang, "settings.schedule_next", {
                date: formatDateTime(scheduleStatus.next_run, lang),
              })}
            </div>
          )}

          {scheduleStatus.last_run_at && (
            <div className="text-xs font-mono" style={{ color: "var(--oc-text-muted)" }}>
              {tr(lang, "settings.schedule_last", {
                date: formatDateTime(scheduleStatus.last_run_at, lang),
                files: scheduleStatus.last_run_files ?? 0,
                errors: scheduleStatus.last_run_errors ?? 0,
              })}
            </div>
          )}

          <button
            type="button"
            disabled={!scheduleStatus.supported}
            onClick={() => void saveSchedule(false)}
            className="oc-btn-primary w-full h-9 text-xs cursor-pointer"
          >
            {tr(lang, "settings.schedule_apply")}
          </button>
        </div>

        {/* OpenCleaner Auto-Updates */}
        <div className="oc-card p-5 space-y-3 lg:col-start-2">
          <div className="flex items-center gap-2">
            <ArrowUpCircle className="w-4 h-4" style={{ color: "var(--oc-accent)" }} />
            <h2 className="font-semibold text-[13px]">{tr(lang, "settings.updates")}</h2>
          </div>

          <label className="flex items-center gap-2.5 text-xs font-medium cursor-pointer">
            <input
              type="checkbox"
              checked={prefs.background_updates}
              onChange={(e) =>
                onChangePrefs({ ...prefs, background_updates: e.target.checked })
              }
              className="accent-[var(--oc-accent)]"
            />
            <span>{tr(lang, "updates.self_background")}</span>
          </label>

          <p className="text-xs leading-relaxed" style={{ color: "var(--oc-text-muted)" }}>
            {tr(lang, "settings.background_updates_hint")}
          </p>
        </div>
      </div>

      <ConfirmActionModal
        open={confirmReplaceOpen}
        lang={lang}
        title={tr(lang, "settings.schedule_replace_title")}
        message={tr(lang, "settings.schedule_replace_warning")}
        confirmLabel={tr(lang, "settings.schedule_replace")}
        onConfirm={() => void saveSchedule(true)}
        onCancel={() => setConfirmReplaceOpen(false)}
      />
    </div>
  );
}
