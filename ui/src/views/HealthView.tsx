import { useCallback, useEffect, useRef, useState } from "react";
import {
  Activity,
  Cpu,
  Download,
  HardDrive,
  Trash2,
  Wifi,
  Clock,
  ArrowRight,
  Loader2,
  CheckCircle2,
  RefreshCw,
} from "lucide-react";
import type {
  HealthFullResult,
  HealthQuickSnapshot,
  HealthSeverity,
  Language,
  SpaceTrendPoint,
} from "../types/api";
import { tr } from "../lib/i18n";
import { formatBytes, formatDateTime, formatDuration } from "../lib/format";
import { api } from "../lib/tauri";
import { ConfirmActionModal } from "../components/ConfirmActionModal";
import type { NavSection } from "../components/Sidebar";
import type { ToolId } from "./ToolsHubView";

interface HealthViewProps {
  lang: Language;
  busy: boolean;
  onStartBusy: (label: string) => void;
  onEndBusy: () => void;
  onToast: (msg: string, kind?: "info" | "success" | "error") => void;
  onScoreLoaded?: (score: number) => void;
  onNavigate: (
    section: NavSection,
    tool?: ToolId | null,
    cleanMode?: "smart" | "detailed"
  ) => void;
}

function ScoreRing({
  score,
  maxScore,
  grade,
  loading,
}: {
  score: number | null;
  maxScore: number;
  grade: string;
  loading: boolean;
}) {
  const ratio = score !== null && maxScore > 0 ? Math.max(0, Math.min(1, score / maxScore)) : 0;
  const radius = 48;
  const circ = 2 * Math.PI * radius;
  const offset = circ * (1 - ratio);
  const strokeColor =
    score === null
      ? "var(--oc-accent)"
      : ratio >= 0.8
        ? "var(--oc-ok)"
        : ratio >= 0.55
          ? "var(--oc-warn)"
          : "var(--oc-danger)";

  return (
    <div className="relative w-28 h-28 flex items-center justify-center shrink-0">
      <svg className="w-28 h-28 -rotate-90" viewBox="0 0 112 112">
        <circle cx="56" cy="56" r={radius} fill="none" stroke="var(--oc-input)" strokeWidth="7" />
        <circle
          cx="56"
          cy="56"
          r={radius}
          fill="none"
          stroke={strokeColor}
          strokeWidth="7"
          strokeLinecap="round"
          strokeDasharray={circ}
          strokeDashoffset={offset}
          className="transition-all duration-500 ease-out"
        />
      </svg>
      <div className="absolute inset-0 flex flex-col items-center justify-center">
        {loading && score === null ? (
          <Loader2 className="w-5 h-5 animate-spin" style={{ color: "var(--oc-accent)" }} />
        ) : (
          <>
            <span className="text-[28px] font-semibold tabular-nums leading-none">
              {score ?? "—"}
            </span>
            <span className="text-[11px] mt-1 font-medium" style={{ color: "var(--oc-text-muted)" }}>
              / {maxScore} · {grade || "—"}
            </span>
          </>
        )}
      </div>
    </div>
  );
}

function TrendSparkline({ points }: { points: SpaceTrendPoint[] }) {
  if (points.length < 2) return null;
  const values = points.map((p) => p.free_bytes);
  const min = Math.min(...values);
  const max = Math.max(...values);
  const span = Math.max(1, max - min);
  const w = 280;
  const h = 52;
  const coords = values.map((v, idx) => {
    const x = (idx / (values.length - 1)) * w;
    const y = h - 6 - ((v - min) / span) * (h - 12);
    return `${x.toFixed(1)},${y.toFixed(1)}`;
  });

  return (
    <svg viewBox={`0 0 ${w} ${h}`} className="w-full h-12 overflow-visible">
      <polyline
        fill="none"
        stroke="var(--oc-accent)"
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
        points={coords.join(" ")}
      />
    </svg>
  );
}

function severityDot(sev: HealthSeverity): string {
  switch (sev) {
    case "Critical":
      return "var(--oc-danger)";
    case "Warning":
      return "var(--oc-warn)";
    case "Advice":
      return "var(--oc-accent)";
    default:
      return "var(--oc-ok)";
  }
}

export function HealthView({
  lang,
  busy,
  onStartBusy,
  onEndBusy,
  onToast,
  onScoreLoaded,
  onNavigate,
}: HealthViewProps) {
  const [snapshot, setSnapshot] = useState<HealthQuickSnapshot | null>(null);
  const [full, setFull] = useState<HealthFullResult | null>(null);
  const [analyzingLocal, setAnalyzingLocal] = useState(false);
  const [confirmRecycle, setConfirmRecycle] = useState(false);
  const [confirmDns, setConfirmDns] = useState(false);
  const autoRanRef = useRef(false);

  const loadSnapshot = useCallback(() => {
    api.healthQuickSnapshot().then(setSnapshot).catch(() => {});
  }, []);

  const runFullAnalyze = useCallback(async () => {
    if (busy || analyzingLocal) return;
    setAnalyzingLocal(true);
    onStartBusy(tr(lang, "common.analyzing"));
    try {
      const res = await api.healthFullAnalyze();
      setFull(res);
      onScoreLoaded?.(res.report.score);
      loadSnapshot();
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setAnalyzingLocal(false);
      onEndBusy();
    }
  }, [busy, analyzingLocal, lang, loadSnapshot, onStartBusy, onEndBusy, onToast, onScoreLoaded]);

  useEffect(() => {
    loadSnapshot();
    if (!autoRanRef.current && !busy) {
      autoRanRef.current = true;
      void runFullAnalyze();
    }
  }, [loadSnapshot, runFullAnalyze, busy]);

  async function handleExport() {
    try {
      const path = await api.healthExport();
      onToast(`${tr(lang, "health.exported")} (${path})`, "success");
    } catch (err) {
      onToast(String(err), "error");
    }
  }

  async function handleEmptyRecycle() {
    setConfirmRecycle(false);
    if (busy) return;
    onStartBusy(tr(lang, "health.recycle.empty"));
    try {
      const msg = await api.emptyRecycleBin();
      onToast(msg, "success");
      loadSnapshot();
      void runFullAnalyze();
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      onEndBusy();
    }
  }

  async function handleFlushDns() {
    setConfirmDns(false);
    if (busy) return;
    onStartBusy(tr(lang, "health.dns.flush"));
    try {
      const msg = await api.flushDns();
      onToast(msg, "success");
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      onEndBusy();
    }
  }

  const memTotal = snapshot?.total_memory_bytes ?? 0;
  const memAvail = snapshot?.available_memory_bytes ?? 0;
  const memUsed = Math.max(0, memTotal - memAvail);
  const memPct = memTotal > 0 ? Math.round((memUsed / memTotal) * 100) : 0;

  return (
    <div className="space-y-4 oc-animate-in">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-[19px] font-semibold tracking-[-0.015em]">
            {tr(lang, "health.title")}
          </h1>
          <p className="text-xs mt-0.5" style={{ color: "var(--oc-text-muted)" }}>
            {tr(lang, "health.subtitle")}
          </p>
        </div>
        <div className="flex items-center gap-2">
          <button
            type="button"
            disabled={!full}
            onClick={() => void handleExport()}
            className="oc-btn-secondary h-8 px-3 text-xs flex items-center gap-1.5 cursor-pointer"
          >
            <Download className="w-3.5 h-3.5" />
            JSON
          </button>
          <button
            type="button"
            disabled={busy || analyzingLocal}
            onClick={() => void runFullAnalyze()}
            className="oc-btn-primary h-8 px-3.5 text-xs flex items-center gap-1.5 cursor-pointer"
          >
            {analyzingLocal ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <RefreshCw className="w-3.5 h-3.5" />
            )}
            {tr(lang, "common.refresh")}
          </button>
        </div>
      </div>

      {/* Band 1: Score + 5 Category Bars + System & Hardware Card */}
      <div className="grid grid-cols-1 lg:grid-cols-3 gap-4">
        <div className="oc-card p-5 lg:col-span-2 flex flex-col sm:flex-row items-center gap-6">
          <ScoreRing
            score={full ? full.report.score : null}
            maxScore={full?.report.max_score ?? 100}
            grade={full?.report.grade ?? ""}
            loading={analyzingLocal}
          />
          <div className="flex-1 w-full space-y-2.5">
            <div className="flex items-center justify-between gap-2">
              <span className="font-semibold text-[13px]">{tr(lang, "health.score")}</span>
              {full && (
                <span
                  className="px-2 py-0.5 rounded-[5px] text-[11px] font-medium font-mono tabular-nums"
                  style={{ backgroundColor: "var(--oc-accent-soft)", color: "var(--oc-accent)" }}
                >
                  {tr(lang, "health.reclaimable", {
                    size: formatBytes(full.report.reclaimable_bytes, lang),
                  })}
                </span>
              )}
            </div>

            {full ? (
              full.report.sections.map((sec) => {
                const pct = sec.max_score > 0 ? Math.round((sec.score / sec.max_score) * 100) : 0;
                return (
                  <div key={sec.id} className="space-y-1">
                    <div className="flex justify-between text-xs">
                      <span>{sec.title}</span>
                      <span
                        className="font-mono tabular-nums font-medium"
                        style={{ color: "var(--oc-text-muted)" }}
                      >
                        {sec.score}/{sec.max_score}
                      </span>
                    </div>
                    <div
                      className="h-1.5 rounded-full overflow-hidden"
                      style={{ backgroundColor: "var(--oc-input)" }}
                    >
                      <div
                        className="h-full rounded-full transition-all duration-500"
                        style={{
                          width: `${pct}%`,
                          backgroundColor:
                            pct >= 80
                              ? "var(--oc-ok)"
                              : pct >= 55
                                ? "var(--oc-warn)"
                                : "var(--oc-danger)",
                        }}
                      />
                    </div>
                  </div>
                );
              })
            ) : (
              <div className="space-y-2.5 pt-1">
                {Array.from({ length: 5 }).map((_, i) => (
                  <div key={i} className="space-y-1">
                    <div
                      className="h-3 w-28 rounded animate-pulse"
                      style={{ backgroundColor: "var(--oc-input)" }}
                    />
                    <div
                      className="h-1.5 w-full rounded-full animate-pulse"
                      style={{ backgroundColor: "var(--oc-input)" }}
                    />
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>

        {/* System & Hardware */}
        <div className="oc-card p-5 flex flex-col justify-between space-y-3">
          <div className="flex items-center justify-between">
            <span className="font-semibold text-[13px] flex items-center gap-2">
              <Cpu className="w-4 h-4" style={{ color: "var(--oc-accent)" }} />
              {tr(lang, "health.system_card")}
            </span>
            <span className="text-[11px] font-mono tabular-nums" style={{ color: "var(--oc-text-subtle)" }}>
              {snapshot ? `${snapshot.logical_processors} threads` : ""}
            </span>
          </div>

          <div className="space-y-0.5">
            <div className="text-xs font-semibold truncate">
              {snapshot ? `${snapshot.os_name} ${snapshot.os_version}` : tr(lang, "common.loading")}
            </div>
            <div className="text-[11px] truncate" style={{ color: "var(--oc-text-muted)" }}>
              {snapshot?.cpu_name ?? ""}
            </div>
          </div>

          <div className="space-y-1.5 pt-1">
            <div className="flex justify-between text-xs">
              <span style={{ color: "var(--oc-text-muted)" }}>{tr(lang, "health.memory")}</span>
              <span className="font-mono tabular-nums font-medium">
                {snapshot
                  ? `${memPct}% · ${formatBytes(memUsed, lang)} / ${formatBytes(memTotal, lang)}`
                  : "—"}
              </span>
            </div>
            <div
              className="h-1.5 rounded-full overflow-hidden"
              style={{ backgroundColor: "var(--oc-input)" }}
            >
              <div
                className="h-full rounded-full transition-all duration-500"
                style={{
                  width: `${memPct}%`,
                  backgroundColor: memPct > 85 ? "var(--oc-warn)" : "var(--oc-accent)",
                }}
              />
            </div>
          </div>

          <div
            className="grid grid-cols-2 gap-2 pt-2.5 border-t text-xs"
            style={{ borderColor: "var(--oc-border)" }}
          >
            <div className="flex items-center gap-1.5 font-mono tabular-nums" style={{ color: "var(--oc-text-muted)" }}>
              <Clock className="w-3.5 h-3.5 shrink-0" />
              <span>{snapshot ? formatDuration(snapshot.uptime_secs, lang) : "—"}</span>
            </div>
            <button
              type="button"
              onClick={() => onNavigate("tools", "startup")}
              className="flex items-center justify-end gap-1.5 font-medium hover:underline cursor-pointer tabular-nums"
              style={{ color: "var(--oc-accent)" }}
            >
              <Activity className="w-3.5 h-3.5 shrink-0" />
              <span>{snapshot ? `${snapshot.enabled_startup_count} startup` : "—"}</span>
            </button>
          </div>
        </div>
      </div>

      {/* Band 2: Flattened Recommendations + Maintenance + Trend */}
      <div className="grid grid-cols-1 lg:grid-cols-3 gap-4 items-start">
        <div className="oc-card overflow-hidden lg:col-span-2">
          <div
            className="px-5 py-3 border-b flex items-center justify-between"
            style={{ borderColor: "var(--oc-border)" }}
          >
            <h2 className="font-semibold text-[13px]">{tr(lang, "health.recommendations")}</h2>
            {full && (
              <span className="text-xs font-mono tabular-nums" style={{ color: "var(--oc-text-subtle)" }}>
                {full.report.findings.length}
              </span>
            )}
          </div>

          {!full ? (
            <div className="p-5 space-y-2.5">
              {Array.from({ length: 4 }).map((_, i) => (
                <div
                  key={i}
                  className="h-12 rounded-lg animate-pulse"
                  style={{ backgroundColor: "var(--oc-card-elevated)" }}
                />
              ))}
            </div>
          ) : full.report.findings.length === 0 ? (
            <div className="px-5 py-8 flex items-center gap-2.5 text-xs" style={{ color: "var(--oc-ok)" }}>
              <CheckCircle2 className="w-4 h-4" />
              <span>{tr(lang, "health.all_good")}</span>
            </div>
          ) : (
            <div className="divide-y" style={{ borderColor: "var(--oc-border)" }}>
              {full.report.findings.map((f) => (
                <div
                  key={f.id}
                  className="px-5 py-3.5 flex items-center justify-between gap-4 oc-row-hover"
                  style={{ borderColor: "var(--oc-border)" }}
                >
                  <div className="flex items-start gap-3 min-w-0">
                    <span
                      className="w-2 h-2 rounded-full mt-1.5 shrink-0"
                      style={{ backgroundColor: severityDot(f.severity) }}
                    />
                    <div className="min-w-0 space-y-0.5">
                      <div className="flex items-center gap-2 flex-wrap">
                        <span className="text-[13px] font-medium">{f.title}</span>
                        {f.reclaimable_bytes ? (
                          <span
                            className="px-1.5 py-0.5 rounded-[5px] text-[11px] font-mono tabular-nums"
                            style={{
                              backgroundColor: "var(--oc-card-elevated)",
                              color: "var(--oc-text-muted)",
                            }}
                          >
                            {formatBytes(f.reclaimable_bytes, lang)}
                          </span>
                        ) : null}
                      </div>
                      <div className="text-xs" style={{ color: "var(--oc-text-muted)" }}>
                        {f.detail}
                      </div>
                      <div className="text-[11px]" style={{ color: "var(--oc-text-subtle)" }}>
                        {f.recommendation}
                      </div>
                    </div>
                  </div>

                  {f.action && (
                    <button
                      type="button"
                      onClick={() => {
                        if (f.action === "disk") onNavigate("disk");
                        else if (f.action === "startup") onNavigate("tools", "startup");
                        else if (f.action === "privacy") onNavigate("tools", "privacy");
                        else if (f.action === "updates") onNavigate("tools", "updates");
                        else if (f.action === "recycle") setConfirmRecycle(true);
                        else onNavigate("clean", null, "smart");
                      }}
                      className="oc-btn-secondary h-7 px-2.5 text-xs flex items-center gap-1 shrink-0 cursor-pointer"
                    >
                      <span>
                        {f.action === "recycle"
                          ? tr(lang, "health.recycle_manage")
                          : f.action === "disk"
                            ? tr(lang, "health.disk_explore")
                            : tr(lang, "health.startup_manage")}
                      </span>
                      <ArrowRight className="w-3 h-3" />
                    </button>
                  )}
                </div>
              ))}
            </div>
          )}
        </div>

        {/* Right column: Flat Maintenance Card + Trend */}
        <div className="space-y-4">
          <div className="oc-card overflow-hidden">
            <div className="px-4 py-3 border-b" style={{ borderColor: "var(--oc-border)" }}>
              <h3 className="font-semibold text-[13px]">{tr(lang, "health.maintenance_card")}</h3>
            </div>
            <div className="divide-y" style={{ borderColor: "var(--oc-border)" }}>
              <div
                className="px-4 py-3 flex items-center justify-between gap-2 oc-row-hover"
                style={{ borderColor: "var(--oc-border)" }}
              >
                <div className="flex items-center gap-2.5 min-w-0">
                  <Trash2 className="w-4 h-4 shrink-0" style={{ color: "var(--oc-accent)" }} />
                  <div className="min-w-0">
                    <div className="text-xs font-medium">{tr(lang, "health.recycle.title")}</div>
                    <div className="text-[11px] font-mono tabular-nums" style={{ color: "var(--oc-text-muted)" }}>
                      {snapshot
                        ? `${formatBytes(snapshot.recycle_bytes, lang)} · ${snapshot.recycle_items} el.`
                        : "—"}
                    </div>
                  </div>
                </div>
                <button
                  type="button"
                  disabled={busy || !snapshot || snapshot.recycle_items === 0}
                  onClick={() => setConfirmRecycle(true)}
                  className="oc-btn-secondary h-7 px-2.5 text-[11px] cursor-pointer"
                >
                  {tr(lang, "health.recycle_manage")}
                </button>
              </div>

              <div
                className="px-4 py-3 flex items-center justify-between gap-2 oc-row-hover"
                style={{ borderColor: "var(--oc-border)" }}
              >
                <div className="flex items-center gap-2.5 min-w-0">
                  <Wifi className="w-4 h-4 shrink-0" style={{ color: "var(--oc-accent)" }} />
                  <div className="min-w-0">
                    <div className="text-xs font-medium">{tr(lang, "health.dns.title")}</div>
                    <div className="text-[11px] font-mono" style={{ color: "var(--oc-text-subtle)" }}>
                      ipconfig /flushdns
                    </div>
                  </div>
                </div>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => setConfirmDns(true)}
                  className="oc-btn-secondary h-7 px-2.5 text-[11px] cursor-pointer"
                >
                  {tr(lang, "health.recycle_manage")}
                </button>
              </div>
            </div>
          </div>

          <div className="oc-card p-4 space-y-3">
            <h3 className="font-semibold text-[13px]">{tr(lang, "health.trend")}</h3>
            {snapshot && snapshot.trend.points.length >= 2 ? (
              <>
                <TrendSparkline points={snapshot.trend.points} />
                {snapshot.trend.delta_bytes !== null && (
                  <p className="text-xs" style={{ color: "var(--oc-text-muted)" }}>
                    {tr(lang, "health.trend.delta", {
                      drive: snapshot.trend.drive,
                      delta: formatBytes(Math.abs(snapshot.trend.delta_bytes), lang),
                      direction: tr(
                        lang,
                        snapshot.trend.delta_bytes >= 0 ? "health.trend.up" : "health.trend.down"
                      ),
                    })}
                  </p>
                )}
              </>
            ) : (
              <p className="text-xs" style={{ color: "var(--oc-text-muted)" }}>
                {tr(lang, "health.trend.empty")}
              </p>
            )}

            <div className="pt-3 border-t text-xs space-y-1" style={{ borderColor: "var(--oc-border)" }}>
              <div className="font-medium">{tr(lang, "health.history")}</div>
              <div style={{ color: "var(--oc-text-muted)" }}>
                {snapshot && snapshot.history.cleanups > 0
                  ? tr(lang, "health.history.summary", {
                      cleanups: snapshot.history.cleanups,
                      files: snapshot.history.files,
                      bytes: formatBytes(snapshot.history.bytes, lang),
                    })
                  : tr(lang, "health.no_history")}
              </div>
              {snapshot?.history.last_cleanup_utc && (
                <div style={{ color: "var(--oc-text-subtle)" }}>
                  {tr(lang, "health.history.last", {
                    date: formatDateTime(snapshot.history.last_cleanup_utc, lang),
                  })}
                </div>
              )}
            </div>
          </div>
        </div>
      </div>

      {/* Band 3: Volumes & Storage */}
      {snapshot && snapshot.disks.length > 0 && (
        <div className="oc-card p-5 space-y-3">
          <div className="flex items-center justify-between">
            <h3 className="font-semibold text-[13px] flex items-center gap-2">
              <HardDrive className="w-4 h-4" style={{ color: "var(--oc-accent)" }} />
              {tr(lang, "health.disks_title")}
            </h3>
            <button
              type="button"
              onClick={() => onNavigate("disk")}
              className="text-xs font-medium hover:underline cursor-pointer"
              style={{ color: "var(--oc-accent)" }}
            >
              {tr(lang, "health.disk_explore")} →
            </button>
          </div>
          <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-3">
            {snapshot.disks.map((d) => {
              const used = Math.max(0, d.total_bytes - d.free_bytes);
              const pct = d.total_bytes > 0 ? Math.round((used / d.total_bytes) * 100) : 0;
              return (
                <div
                  key={d.drive}
                  className="p-3.5 rounded-lg border space-y-2"
                  style={{
                    backgroundColor: "var(--oc-card-elevated)",
                    borderColor: "var(--oc-border)",
                  }}
                >
                  <div className="flex items-center justify-between text-xs">
                    <span className="font-semibold font-mono">
                      {d.drive}{" "}
                      <span className="font-sans font-normal" style={{ color: "var(--oc-text-subtle)" }}>
                        ({d.file_system})
                      </span>
                    </span>
                    <span className="font-mono tabular-nums font-medium">{pct}%</span>
                  </div>
                  <div
                    className="h-1.5 rounded-full overflow-hidden"
                    style={{ backgroundColor: "var(--oc-input)" }}
                  >
                    <div
                      className="h-full rounded-full"
                      style={{
                        width: `${pct}%`,
                        backgroundColor: pct > 88 ? "var(--oc-danger)" : "var(--oc-accent)",
                      }}
                    />
                  </div>
                  <div className="text-[11px] font-mono tabular-nums" style={{ color: "var(--oc-text-muted)" }}>
                    {formatBytes(d.free_bytes, lang)} {tr(lang, "smart.disk_free").toLowerCase()} /{" "}
                    {formatBytes(d.total_bytes, lang)}
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      )}

      <ConfirmActionModal
        open={confirmRecycle}
        lang={lang}
        title={tr(lang, "health.recycle.title")}
        message={tr(lang, "health.recycle.confirm")}
        confirmLabel={tr(lang, "health.recycle.empty")}
        danger
        onConfirm={() => void handleEmptyRecycle()}
        onCancel={() => setConfirmRecycle(false)}
      />

      <ConfirmActionModal
        open={confirmDns}
        lang={lang}
        title={tr(lang, "health.dns.title")}
        message={tr(lang, "health.dns.confirm")}
        confirmLabel={tr(lang, "health.dns.flush")}
        onConfirm={() => void handleFlushDns()}
        onCancel={() => setConfirmDns(false)}
      />
    </div>
  );
}
