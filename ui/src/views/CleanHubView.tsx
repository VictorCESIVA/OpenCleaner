import { useEffect, useMemo, useRef, useState } from "react";
import {
  ScanSearch,
  SlidersHorizontal,
  Search,
  Download,
  FolderOpen,
  CheckCircle2,
  AlertTriangle,
  ChevronDown,
  ChevronRight,
  HardDrive,
  ShieldCheck,
  Loader2,
  Cpu,
  Trash2,
  Rocket,
  ArrowUpCircle,
  HeartPulse,
  Check,
  ArrowRight,
} from "lucide-react";
import type {
  CleanOptionsDto,
  CleanableItem,
  HealthQuickSnapshot,
  Language,
  PluginCategory,
  PluginDescriptor,
  RiskLevel,
  SmartScanResult,
  SystemDriveInfo,
} from "../types/api";
import { tr } from "../lib/i18n";
import { formatBytes } from "../lib/format";
import { api } from "../lib/tauri";
import { ConfirmCleanModal } from "../components/ConfirmCleanModal";
import type { NavSection } from "../components/Sidebar";
import type { ToolId } from "./ToolsHubView";

interface CleanHubViewProps {
  lang: Language;
  mode: "smart" | "detailed";
  onChangeMode: (mode: "smart" | "detailed") => void;
  systemDrive: SystemDriveInfo | null;
  pulse: HealthQuickSnapshot | null;
  busy: boolean;
  onStartBusy: (label: string) => void;
  onEndBusy: () => void;
  onToast: (msg: string, kind?: "info" | "success" | "error") => void;
  onRefreshDrive: () => void;
  onNavigate: (
    section: NavSection,
    tool?: ToolId | null,
    cleanMode?: "smart" | "detailed"
  ) => void;
}

const CATEGORIES: PluginCategory[] = [
  "System",
  "Browser",
  "Applications",
  "Registry",
  "Advanced",
];

function RiskBadge({ risk, lang }: { risk: RiskLevel; lang: Language }) {
  const styles =
    risk === "Safe"
      ? { bg: "var(--oc-ok-bg)", fg: "var(--oc-ok)" }
      : risk === "Recommended"
        ? { bg: "var(--oc-warn-bg)", fg: "var(--oc-warn)" }
        : { bg: "var(--oc-danger-bg)", fg: "var(--oc-danger)" };

  return (
    <span
      className="inline-flex items-center px-1.5 py-0.5 rounded-[5px] text-[11px] font-medium"
      style={{ backgroundColor: styles.bg, color: styles.fg }}
    >
      {tr(lang, `risk.${risk}`)}
    </span>
  );
}

export function CleanHubView({
  lang,
  mode,
  onChangeMode,
  systemDrive,
  pulse,
  busy,
  onStartBusy,
  onEndBusy,
  onToast,
  onRefreshDrive,
  onNavigate,
}: CleanHubViewProps) {
  // Smart clean state
  const [smartModules, setSmartModules] = useState<SmartScanResult[] | null>(null);
  const [smartConfirmOpen, setSmartConfirmOpen] = useState(false);
  const [smartNotice, setSmartNotice] = useState<{ text: string; errors: string[] } | null>(null);
  const [expandedSmartModule, setExpandedSmartModule] = useState<string | null>(null);

  // Detailed clean state
  const [plugins, setPlugins] = useState<PluginDescriptor[]>([]);
  const [category, setCategory] = useState<PluginCategory>("System");
  const [excludedPlugins, setExcludedPlugins] = useState<Set<string>>(new Set());
  const [options, setOptions] = useState<CleanOptionsDto | null>(null);
  const [showOptions, setShowOptions] = useState(false);
  const [detailedItems, setDetailedItems] = useState<CleanableItem[] | null>(null);
  const [detailedErrors, setDetailedErrors] = useState<string[]>([]);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [search, setSearch] = useState("");
  const [riskFilter, setRiskFilter] = useState<"ALL" | RiskLevel>("ALL");
  const [detailedConfirmOpen, setDetailedConfirmOpen] = useState(false);
  const searchInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    api.listPlugins(lang).then(setPlugins).catch(() => {});
    api.getCleanOptions().then(setOptions).catch(() => {});
  }, [lang]);

  // Keyboard shortcuts: F5 rescan, Ctrl+F search, Ctrl+E export
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "F5") {
        e.preventDefault();
        if (mode === "smart") void runSmartAnalyze();
        else void runDetailedAnalyze();
      } else if (e.ctrlKey && e.key.toLowerCase() === "f" && mode === "detailed") {
        e.preventDefault();
        searchInputRef.current?.focus();
      } else if (
        e.ctrlKey &&
        e.key.toLowerCase() === "e" &&
        mode === "detailed" &&
        detailedItems?.length
      ) {
        e.preventDefault();
        void handleExportDetailed();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  // -------------------------------------------------------------------------
  // Smart Clean handlers
  // -------------------------------------------------------------------------

  const smartTotals = useMemo(() => {
    if (!smartModules) return { count: 0, bytes: 0 };
    return smartModules.reduce(
      (acc, m) => ({ count: acc.count + m.items.length, bytes: acc.bytes + m.total_size }),
      { count: 0, bytes: 0 }
    );
  }, [smartModules]);

  async function runSmartAnalyze() {
    if (busy) return;
    setSmartNotice(null);
    onStartBusy(tr(lang, "smart.analyzing"));
    try {
      const modules = await api.smartAnalyze();
      setSmartModules(modules);
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      onEndBusy();
    }
  }

  async function runSmartClean(createBackup: boolean) {
    setSmartConfirmOpen(false);
    if (busy) return;
    onStartBusy(tr(lang, "common.cleaning"));
    try {
      const res = await api.smartClean(createBackup);
      const summary = tr(lang, "smart.result", {
        n: res.items_cleaned,
        size: formatBytes(res.bytes_freed, lang),
      });
      setSmartNotice({ text: summary, errors: res.errors });
      setSmartModules(null);
      onToast(summary, res.errors.length ? "info" : "success");
      onRefreshDrive();
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      onEndBusy();
    }
  }

  // -------------------------------------------------------------------------
  // Detailed Clean handlers
  // -------------------------------------------------------------------------

  const categoryPlugins = useMemo(
    () => plugins.filter((p) => p.category === category),
    [plugins, category]
  );

  const activeCategoryIds = useMemo(
    () =>
      categoryPlugins
        .filter((p) => p.available && !excludedPlugins.has(p.id))
        .map((p) => p.id),
    [categoryPlugins, excludedPlugins]
  );

  const filteredItems = useMemo(() => {
    if (!detailedItems) return [];
    const q = search.trim().toLowerCase();
    return detailedItems.filter((item) => {
      if (riskFilter !== "ALL" && item.risk_level !== riskFilter) return false;
      if (!q) return true;
      return (
        item.path.toLowerCase().includes(q) ||
        item.description.toLowerCase().includes(q)
      );
    });
  }, [detailedItems, search, riskFilter]);

  const selectedSummary = useMemo(() => {
    if (!detailedItems) return { list: [] as CleanableItem[], bytes: 0 };
    const list = detailedItems.filter((i) => selectedIds.has(i.id));
    const bytes = list.reduce((acc, i) => acc + Math.max(0, i.size), 0);
    return { list, bytes };
  }, [detailedItems, selectedIds]);

  async function runDetailedAnalyze() {
    if (busy || activeCategoryIds.length === 0) return;
    setDetailedItems(null);
    setDetailedErrors([]);
    setSelectedIds(new Set());
    onStartBusy(tr(lang, "common.analyzing"));
    try {
      const report = await api.detailedAnalyze(activeCategoryIds);
      setDetailedItems(report.items);
      setDetailedErrors(report.errors);
      const safeIds = new Set(
        report.items.filter((i) => i.risk_level === "Safe").map((i) => i.id)
      );
      setSelectedIds(safeIds);
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      onEndBusy();
    }
  }

  async function runDetailedClean(createBackup: boolean) {
    setDetailedConfirmOpen(false);
    if (busy || selectedSummary.list.length === 0) return;
    onStartBusy(tr(lang, "common.cleaning"));
    try {
      const results = await api.detailedClean(selectedSummary.list, createBackup);
      let cleaned = 0;
      let freed = 0;
      const errors: string[] = [];
      for (const r of results) {
        if (r.success) {
          cleaned += r.items_processed ?? 0;
          freed += r.bytes_recovered ?? 0;
        } else {
          errors.push(r.message);
        }
      }
      const msg = tr(lang, "smart.result", {
        n: cleaned,
        size: formatBytes(freed, lang),
      });
      onToast(msg, errors.length ? "info" : "success");
      setDetailedItems((prev) =>
        prev ? prev.filter((item) => !selectedIds.has(item.id)) : null
      );
      setSelectedIds(new Set());
      if (errors.length) setDetailedErrors(errors);
      onRefreshDrive();
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      onEndBusy();
    }
  }

  async function handleExportDetailed() {
    if (!detailedItems?.length) return;
    try {
      const outPath = await api.exportScanReport(detailedItems);
      onToast(`${tr(lang, "clean.exported")} (${outPath})`, "success");
    } catch (err) {
      onToast(String(err), "error");
    }
  }

  async function updateOptions(next: CleanOptionsDto) {
    setOptions(next);
    try {
      await api.setCleanOptions(next);
    } catch (err) {
      onToast(String(err), "error");
    }
  }

  const driveUsed =
    systemDrive && systemDrive.total_bytes > 0
      ? Math.max(0, systemDrive.total_bytes - systemDrive.free_bytes)
      : 0;
  const drivePct =
    systemDrive && systemDrive.total_bytes > 0
      ? Math.round((driveUsed / systemDrive.total_bytes) * 100)
      : 0;

  const memTotal = pulse?.total_memory_bytes ?? 0;
  const memUsed = Math.max(0, memTotal - (pulse?.available_memory_bytes ?? 0));
  const memPct = memTotal > 0 ? Math.round((memUsed / memTotal) * 100) : null;

  return (
    <div className="space-y-4 oc-animate-in">
      {/* Page Header + Understated Mode Switch */}
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-[19px] font-semibold tracking-[-0.015em]">
            {mode === "smart" ? tr(lang, "smart.title") : tr(lang, "clean.title")}
          </h1>
          <p className="text-xs mt-0.5" style={{ color: "var(--oc-text-muted)" }}>
            {mode === "smart" ? tr(lang, "smart.subtitle") : tr(lang, "clean.subtitle")}
          </p>
        </div>

        <div
          className="inline-flex p-0.5 rounded-lg border"
          style={{ backgroundColor: "var(--oc-card)", borderColor: "var(--oc-border)" }}
        >
          <button
            type="button"
            onClick={() => onChangeMode("smart")}
            className="flex items-center gap-1.5 px-3 py-1.5 rounded-[6px] text-xs font-medium transition-colors cursor-pointer"
            style={{
              backgroundColor: mode === "smart" ? "var(--oc-active-row)" : "transparent",
              color: mode === "smart" ? "var(--oc-text)" : "var(--oc-text-muted)",
              boxShadow: mode === "smart" ? "var(--oc-inset-highlight)" : undefined,
            }}
          >
            <ScanSearch className="w-3.5 h-3.5" style={mode === "smart" ? { color: "var(--oc-accent)" } : undefined} />
            {tr(lang, "nav.smart")}
          </button>
          <button
            type="button"
            onClick={() => onChangeMode("detailed")}
            className="flex items-center gap-1.5 px-3 py-1.5 rounded-[6px] text-xs font-medium transition-colors cursor-pointer"
            style={{
              backgroundColor: mode === "detailed" ? "var(--oc-active-row)" : "transparent",
              color: mode === "detailed" ? "var(--oc-text)" : "var(--oc-text-muted)",
              boxShadow: mode === "detailed" ? "var(--oc-inset-highlight)" : undefined,
            }}
          >
            <SlidersHorizontal
              className="w-3.5 h-3.5"
              style={mode === "detailed" ? { color: "var(--oc-accent)" } : undefined}
            />
            {tr(lang, "nav.clean")}
          </button>
        </div>
      </div>

      {/* ================================================================= */}
      {/* SMART CLEAN                                                       */}
      {/* ================================================================= */}
      {mode === "smart" && (
        <div className="space-y-4">
          {smartNotice && (
            <div
              className="oc-card p-3.5 flex items-start gap-3"
              style={{ borderColor: "var(--oc-accent-border)" }}
            >
              <CheckCircle2 className="w-4 h-4 mt-0.5 shrink-0" style={{ color: "var(--oc-ok)" }} />
              <div className="min-w-0">
                <div className="font-semibold text-xs">{smartNotice.text}</div>
                {smartNotice.errors.length > 0 && (
                  <ul className="mt-1 text-xs space-y-0.5" style={{ color: "var(--oc-warn)" }}>
                    {smartNotice.errors.slice(0, 5).map((e, i) => (
                      <li key={i}>• {e}</li>
                    ))}
                  </ul>
                )}
              </div>
            </div>
          )}

          {/* Command Panel (left 2 cols) + System Drive C: (right 1 col) */}
          <div className="grid grid-cols-1 lg:grid-cols-3 gap-4 items-stretch">
            <div className="oc-card p-5 lg:col-span-2 flex flex-col justify-between space-y-4">
              <div className="space-y-3">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="space-y-0.5">
                    <h2 className="text-[16px] font-semibold tracking-[-0.01em]">
                      {tr(lang, "smart.hero")}
                    </h2>
                    <p className="text-xs" style={{ color: "var(--oc-text-muted)" }}>
                      {tr(lang, "smart.scope")}
                    </p>
                  </div>
                  <span
                    className="inline-flex items-center gap-1.5 px-2 py-1 rounded-[5px] text-[11px] font-medium border"
                    style={{
                      backgroundColor: "var(--oc-ok-bg)",
                      borderColor: "var(--oc-accent-border)",
                      color: "var(--oc-ok)",
                    }}
                  >
                    <ShieldCheck className="w-3.5 h-3.5" />
                    {tr(lang, "smart.safe_note")}
                  </span>
                </div>

                {/* Scope Indicators */}
                <div className="flex flex-wrap items-center gap-2">
                  {(["smart.scope_temp", "smart.scope_thumbs", "smart.scope_browsers"] as const).map(
                    (key) => (
                      <span
                        key={key}
                        className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md text-xs border"
                        style={{
                          backgroundColor: "var(--oc-card-elevated)",
                          borderColor: "var(--oc-border)",
                          color: "var(--oc-text-muted)",
                        }}
                      >
                        <Check className="w-3 h-3" style={{ color: "var(--oc-accent)" }} />
                        {tr(lang, key)}
                      </span>
                    )
                  )}
                </div>

                {/* Primary Actions */}
                <div className="pt-1 flex flex-wrap items-center gap-2.5">
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void runSmartAnalyze()}
                    className="oc-btn-primary h-9 px-4 text-xs flex items-center gap-2 cursor-pointer"
                  >
                    {busy ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    ) : (
                      <ScanSearch className="w-3.5 h-3.5" />
                    )}
                    {tr(lang, "smart.analyze")}
                  </button>
                  <kbd
                    className="px-2 py-1 rounded-[5px] text-[11px] font-mono border"
                    style={{
                      backgroundColor: "var(--oc-input)",
                      borderColor: "var(--oc-border)",
                      color: "var(--oc-text-muted)",
                    }}
                  >
                    F5
                  </kbd>
                  <button
                    type="button"
                    onClick={() => onChangeMode("detailed")}
                    className="oc-btn-secondary h-9 px-3.5 text-xs flex items-center gap-1.5 cursor-pointer"
                  >
                    {tr(lang, "nav.clean")}
                    <ArrowRight className="w-3 h-3" />
                  </button>
                </div>
              </div>

              {/* Scan Readout & Flat Hairline Module Breakdown */}
              <div className="pt-4 border-t space-y-3" style={{ borderColor: "var(--oc-border)" }}>
                <div className="grid grid-cols-2 gap-4">
                  <div>
                    <div className="text-[11px]" style={{ color: "var(--oc-text-muted)" }}>
                      {tr(lang, "smart.items")}
                    </div>
                    <div className="text-[22px] font-semibold tabular-nums mt-0.5 leading-tight">
                      {smartModules ? smartTotals.count : "—"}
                    </div>
                  </div>
                  <div>
                    <div className="text-[11px]" style={{ color: "var(--oc-text-muted)" }}>
                      {tr(lang, "smart.recoverable")}
                    </div>
                    <div
                      className="text-[22px] font-semibold tabular-nums mt-0.5 leading-tight"
                      style={{ color: smartModules ? "var(--oc-accent)" : "var(--oc-text)" }}
                    >
                      {smartModules ? formatBytes(smartTotals.bytes, lang) : "—"}
                    </div>
                  </div>
                </div>

                {!smartModules ? (
                  <p className="text-xs" style={{ color: "var(--oc-text-subtle)" }}>
                    {tr(lang, "dashboard.empty")}
                  </p>
                ) : smartTotals.count === 0 ? (
                  <div className="flex items-center gap-2 text-xs" style={{ color: "var(--oc-ok)" }}>
                    <CheckCircle2 className="w-4 h-4" />
                    <span>{tr(lang, "smart.no_cache")}</span>
                  </div>
                ) : (
                  <div className="space-y-3">
                    <div
                      className="rounded-lg border overflow-hidden divide-y"
                      style={{
                        borderColor: "var(--oc-border)",
                        backgroundColor: "var(--oc-card-elevated)",
                      }}
                    >
                      {smartModules.map((mod) => {
                        const isExpanded = expandedSmartModule === mod.plugin_id;
                        return (
                          <div key={mod.plugin_id} style={{ borderColor: "var(--oc-border)" }}>
                            <button
                              type="button"
                              onClick={() =>
                                setExpandedSmartModule(isExpanded ? null : mod.plugin_id)
                              }
                              className="w-full px-3.5 py-2.5 flex items-center justify-between text-left cursor-pointer oc-row-hover"
                            >
                              <div className="flex items-center gap-2 min-w-0">
                                {mod.items.length > 0 ? (
                                  isExpanded ? (
                                    <ChevronDown className="w-3.5 h-3.5 shrink-0" />
                                  ) : (
                                    <ChevronRight className="w-3.5 h-3.5 shrink-0" />
                                  )
                                ) : (
                                  <span className="w-3.5" />
                                )}
                                <span className="font-medium text-xs truncate">{mod.plugin_name}</span>
                                {mod.error && (
                                  <span className="text-[11px]" style={{ color: "var(--oc-warn)" }}>
                                    ({mod.error})
                                  </span>
                                )}
                              </div>
                              <div className="flex items-center gap-3 text-xs shrink-0">
                                <span className="tabular-nums" style={{ color: "var(--oc-text-muted)" }}>
                                  {tr(lang, "smart.module_count", { n: mod.items.length })}
                                </span>
                                <span className="font-semibold font-mono tabular-nums">
                                  {formatBytes(mod.total_size, lang)}
                                </span>
                              </div>
                            </button>
                            {isExpanded && mod.items.length > 0 && (
                              <div
                                className="px-4 py-2 border-t max-h-36 overflow-y-auto space-y-1 text-xs"
                                style={{
                                  borderColor: "var(--oc-border)",
                                  backgroundColor: "var(--oc-input)",
                                }}
                              >
                                {mod.items.slice(0, 60).map((it) => (
                                  <div key={it.id} className="flex items-center justify-between gap-3">
                                    <span className="truncate font-mono text-[11px]" style={{ color: "var(--oc-text-muted)" }}>
                                      {it.path}
                                    </span>
                                    <span className="shrink-0 font-mono tabular-nums text-[11px]">
                                      {formatBytes(it.size, lang)}
                                    </span>
                                  </div>
                                ))}
                              </div>
                            )}
                          </div>
                        );
                      })}
                    </div>

                    <div className="flex justify-end">
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => setSmartConfirmOpen(true)}
                        className="oc-btn-primary h-9 px-4 text-xs cursor-pointer"
                      >
                        {tr(lang, "smart.review_clean")}
                      </button>
                    </div>
                  </div>
                )}
              </div>
            </div>

            {/* System Drive Card */}
            <div className="oc-card p-5 flex flex-col justify-between space-y-4">
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                  <HardDrive className="w-4 h-4" style={{ color: "var(--oc-accent)" }} />
                  <span className="font-semibold text-[13px]">{tr(lang, "dashboard.storage")}</span>
                </div>
                {systemDrive && (
                  <span
                    className="px-2 py-0.5 rounded-[5px] text-[11px] font-mono font-medium border"
                    style={{
                      backgroundColor: "var(--oc-input)",
                      borderColor: "var(--oc-border)",
                      color: "var(--oc-text-muted)",
                    }}
                  >
                    {systemDrive.drive.replace("\\", "")}
                  </span>
                )}
              </div>

              {systemDrive ? (
                <div className="space-y-4">
                  <div>
                    <div className="flex items-baseline gap-2">
                      <span className="text-[26px] font-semibold tabular-nums leading-none">
                        {drivePct}%
                      </span>
                      <span className="text-xs" style={{ color: "var(--oc-text-muted)" }}>
                        {tr(lang, "dashboard.used")}
                      </span>
                    </div>
                    <div
                      className="grid gap-1 mt-3"
                      style={{ gridTemplateColumns: "repeat(20, minmax(0, 1fr))" }}
                    >
                      {Array.from({ length: 20 }).map((_, i) => {
                        const filled = ((i + 1) / 20) * 100 <= drivePct;
                        return (
                          <div
                            key={i}
                            className="h-2.5 rounded-[2px]"
                            style={{
                              backgroundColor: filled
                                ? drivePct > 88
                                  ? "var(--oc-danger)"
                                  : "var(--oc-accent)"
                                : "var(--oc-input)",
                            }}
                          />
                        );
                      })}
                    </div>
                  </div>

                  <div
                    className="divide-y border-t text-xs"
                    style={{ borderColor: "var(--oc-border)" }}
                  >
                    <div
                      className="flex justify-between py-2"
                      style={{ borderColor: "var(--oc-border)" }}
                    >
                      <span style={{ color: "var(--oc-text-muted)" }}>
                        {tr(lang, "smart.disk_free")}
                      </span>
                      <span className="font-semibold font-mono tabular-nums">
                        {formatBytes(systemDrive.free_bytes, lang)}
                      </span>
                    </div>
                    <div
                      className="flex justify-between py-2"
                      style={{ borderColor: "var(--oc-border)" }}
                    >
                      <span style={{ color: "var(--oc-text-muted)" }}>
                        {tr(lang, "dashboard.capacity")}
                      </span>
                      <span className="font-semibold font-mono tabular-nums">
                        {formatBytes(systemDrive.total_bytes, lang)}
                      </span>
                    </div>
                  </div>

                  <button
                    type="button"
                    onClick={() => onNavigate("disk")}
                    className="oc-btn-secondary w-full h-8 text-xs flex items-center justify-center gap-1.5 cursor-pointer"
                  >
                    {tr(lang, "health.disk_explore")}
                    <ArrowRight className="w-3 h-3" />
                  </button>
                </div>
              ) : (
                <p className="text-xs" style={{ color: "var(--oc-text-muted)" }}>
                  {tr(lang, "dashboard.drive_unavailable")}
                </p>
              )}
            </div>
          </div>

          {/* System Telemetry Row (Flat, crisp, zero bounce) */}
          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3">
            <button
              type="button"
              onClick={() => onNavigate("health")}
              className="oc-card p-3.5 text-left transition-colors hover:border-[var(--oc-border-strong)] cursor-pointer space-y-1.5"
            >
              <div
                className="flex items-center justify-between text-xs"
                style={{ color: "var(--oc-text-muted)" }}
              >
                <span>{tr(lang, "health.memory")}</span>
                <Cpu className="w-3.5 h-3.5" style={{ color: "var(--oc-text-subtle)" }} />
              </div>
              <div className="text-[17px] font-semibold tabular-nums">
                {memPct !== null ? `${memPct}%` : "—"}
              </div>
              <div className="text-[11px] font-mono tabular-nums truncate" style={{ color: "var(--oc-text-subtle)" }}>
                {pulse
                  ? `${formatBytes(memUsed, lang)} / ${formatBytes(memTotal, lang)}`
                  : tr(lang, "nav.health")}
              </div>
            </button>

            <button
              type="button"
              onClick={() => onNavigate("health")}
              className="oc-card p-3.5 text-left transition-colors hover:border-[var(--oc-border-strong)] cursor-pointer space-y-1.5"
            >
              <div
                className="flex items-center justify-between text-xs"
                style={{ color: "var(--oc-text-muted)" }}
              >
                <span>{tr(lang, "health.recycle.title")}</span>
                <Trash2 className="w-3.5 h-3.5" style={{ color: "var(--oc-text-subtle)" }} />
              </div>
              <div className="text-[17px] font-semibold tabular-nums">
                {pulse ? formatBytes(pulse.recycle_bytes, lang) : "—"}
              </div>
              <div className="text-[11px] tabular-nums" style={{ color: "var(--oc-text-subtle)" }}>
                {pulse
                  ? tr(lang, "smart.module_count", { n: pulse.recycle_items })
                  : tr(lang, "nav.health")}
              </div>
            </button>

            <button
              type="button"
              onClick={() => onNavigate("tools", "startup")}
              className="oc-card p-3.5 text-left transition-colors hover:border-[var(--oc-border-strong)] cursor-pointer space-y-1.5"
            >
              <div
                className="flex items-center justify-between text-xs"
                style={{ color: "var(--oc-text-muted)" }}
              >
                <span>{tr(lang, "nav.startup")}</span>
                <Rocket className="w-3.5 h-3.5" style={{ color: "var(--oc-text-subtle)" }} />
              </div>
              <div className="text-[17px] font-semibold tabular-nums">
                {pulse ? pulse.enabled_startup_count : "—"}
              </div>
              <div className="text-[11px] tabular-nums" style={{ color: "var(--oc-text-subtle)" }}>
                {pulse
                  ? `${pulse.disabled_startup_count} ${tr(lang, "startup.disabled_pill").toLowerCase()}`
                  : tr(lang, "startup.enabled")}
              </div>
            </button>

            <button
              type="button"
              onClick={() => onNavigate("tools", "updates")}
              className="oc-card p-3.5 text-left transition-colors hover:border-[var(--oc-border-strong)] cursor-pointer space-y-1.5"
            >
              <div
                className="flex items-center justify-between text-xs"
                style={{ color: "var(--oc-text-muted)" }}
              >
                <span>
                  {pulse && pulse.history.cleanups > 0
                    ? tr(lang, "smart.last_clean")
                    : tr(lang, "nav.updates")}
                </span>
                {pulse && pulse.history.cleanups > 0 ? (
                  <HeartPulse className="w-3.5 h-3.5" style={{ color: "var(--oc-text-subtle)" }} />
                ) : (
                  <ArrowUpCircle className="w-3.5 h-3.5" style={{ color: "var(--oc-accent)" }} />
                )}
              </div>
              <div className="text-[17px] font-semibold tabular-nums">
                {pulse && pulse.history.cleanups > 0
                  ? formatBytes(pulse.history.bytes, lang)
                  : tr(lang, "nav.updates")}
              </div>
              <div className="text-[11px]" style={{ color: "var(--oc-accent)" }}>
                {tr(lang, "updates.check")} →
              </div>
            </button>
          </div>
        </div>
      )}

      {/* ================================================================= */}
      {/* DETAILED CLEAN                                                    */}
      {/* ================================================================= */}
      {mode === "detailed" && (
        <div className="space-y-4">
          <div className="oc-card p-5 space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex flex-wrap gap-1.5">
                {CATEGORIES.map((cat) => {
                  const active = cat === category;
                  return (
                    <button
                      key={cat}
                      type="button"
                      onClick={() => {
                        setCategory(cat);
                        setDetailedItems(null);
                        setSelectedIds(new Set());
                      }}
                      className="px-3 py-1.5 rounded-[7px] text-xs font-medium transition-colors cursor-pointer border"
                      style={{
                        backgroundColor: active ? "var(--oc-active-row)" : "transparent",
                        color: active ? "var(--oc-text)" : "var(--oc-text-muted)",
                        borderColor: active ? "var(--oc-border-strong)" : "var(--oc-border)",
                      }}
                    >
                      {tr(lang, `cat.${cat}`)}
                    </button>
                  );
                })}
              </div>

              <button
                type="button"
                onClick={() => setShowOptions((v) => !v)}
                className="oc-btn-secondary h-8 px-3 text-xs flex items-center gap-1.5 cursor-pointer"
              >
                <SlidersHorizontal className="w-3.5 h-3.5" />
                {tr(lang, "clean.browser_options")} / {tr(lang, "clean.dev_options")}
                {showOptions ? (
                  <ChevronDown className="w-3.5 h-3.5" />
                ) : (
                  <ChevronRight className="w-3.5 h-3.5" />
                )}
              </button>
            </div>

            {/* Plugin checklist with clean Graphite selection */}
            <div className="grid grid-cols-1 md:grid-cols-2 gap-2">
              {categoryPlugins.map((plugin) => {
                const checked = plugin.available && !excludedPlugins.has(plugin.id);
                return (
                  <label
                    key={plugin.id}
                    className={`flex items-start gap-3 p-3 rounded-lg border transition-colors ${
                      plugin.available ? "cursor-pointer oc-row-hover" : "opacity-50 cursor-not-allowed"
                    }`}
                    style={{
                      backgroundColor: checked ? "var(--oc-active-row)" : "var(--oc-card-elevated)",
                      borderColor: checked ? "var(--oc-border-strong)" : "var(--oc-border)",
                    }}
                  >
                    <input
                      type="checkbox"
                      disabled={!plugin.available}
                      checked={checked}
                      onChange={() => {
                        setExcludedPlugins((prev) => {
                          const next = new Set(prev);
                          if (next.has(plugin.id)) next.delete(plugin.id);
                          else next.add(plugin.id);
                          return next;
                        });
                      }}
                      className="mt-0.5 accent-[var(--oc-accent)]"
                    />
                    <div className="min-w-0">
                      <div className="text-[13px] font-medium">{plugin.name}</div>
                      <div className="text-xs mt-0.5 leading-relaxed" style={{ color: "var(--oc-text-muted)" }}>
                        {plugin.description}
                      </div>
                    </div>
                  </label>
                );
              })}
            </div>

            {showOptions && options && (
              <div
                className="p-4 rounded-lg border grid grid-cols-1 md:grid-cols-2 gap-5"
                style={{ backgroundColor: "var(--oc-input)", borderColor: "var(--oc-border)" }}
              >
                <div className="space-y-2">
                  <div className="text-xs font-medium" style={{ color: "var(--oc-text-muted)" }}>
                    {tr(lang, "clean.browser_options")}
                  </div>
                  <div className="grid grid-cols-2 gap-2 text-xs">
                    {(
                      [
                        ["include_cache", "clean.browser.cache"],
                        ["include_code_cache", "clean.browser.code"],
                        ["include_gpu_cache", "clean.browser.gpu"],
                        ["include_service_workers", "clean.browser.workers"],
                        ["include_favicons", "clean.browser.favicons"],
                        ["include_cookies", "clean.browser.cookies"],
                        ["include_history", "clean.browser.history"],
                      ] as const
                    ).map(([field, label]) => (
                      <label key={field} className="flex items-center gap-2 cursor-pointer">
                        <input
                          type="checkbox"
                          checked={options.browser[field]}
                          onChange={(e) =>
                            void updateOptions({
                              ...options,
                              browser: { ...options.browser, [field]: e.target.checked },
                            })
                          }
                          className="accent-[var(--oc-accent)]"
                        />
                        <span>{tr(lang, label)}</span>
                      </label>
                    ))}
                  </div>
                  <p className="text-[11px]" style={{ color: "var(--oc-warn)" }}>
                    {tr(lang, "clean.browser.sensitive")}
                  </p>
                </div>

                <div className="space-y-2">
                  <div className="text-xs font-medium" style={{ color: "var(--oc-text-muted)" }}>
                    {tr(lang, "clean.dev_options")}
                  </div>
                  <div className="grid grid-cols-2 sm:grid-cols-3 gap-2 text-xs">
                    {(
                      [
                        ["scan_npm_cache", "npm"],
                        ["scan_yarn_cache", "Yarn"],
                        ["scan_nuget_cache", "NuGet"],
                        ["scan_pip_cache", "pip"],
                        ["scan_gradle_cache", "Gradle"],
                        ["scan_vs_code", "VS Code"],
                        ["scan_discord", "Discord"],
                        ["scan_spotify", "Spotify"],
                        ["scan_teams", "Teams"],
                        ["scan_jetbrains", "JetBrains"],
                        ["scan_ai_tools", tr(lang, "clean.dev.ai")],
                        ["scan_node_modules", "node_modules"],
                        ["scan_docker", "Docker"],
                      ] as const
                    ).map(([field, label]) => (
                      <label key={field} className="flex items-center gap-2 cursor-pointer">
                        <input
                          type="checkbox"
                          checked={options.dev[field]}
                          onChange={(e) =>
                            void updateOptions({
                              ...options,
                              dev: { ...options.dev, [field]: e.target.checked },
                            })
                          }
                          className="accent-[var(--oc-accent)]"
                        />
                        <span>{label}</span>
                      </label>
                    ))}
                  </div>
                  <p className="text-[11px]" style={{ color: "var(--oc-text-muted)" }}>
                    {tr(lang, "clean.dev.running_hint")}
                  </p>
                </div>
              </div>
            )}

            <div className="flex items-center justify-between pt-1">
              <span className="text-xs" style={{ color: "var(--oc-warn)" }}>
                {category === "Registry" || category === "Advanced"
                  ? tr(lang, "clean.expert_warning")
                  : ""}
              </span>
              <button
                type="button"
                disabled={busy || activeCategoryIds.length === 0}
                onClick={() => void runDetailedAnalyze()}
                className="oc-btn-primary h-9 px-4 text-xs flex items-center gap-2 cursor-pointer"
              >
                {busy && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                {tr(lang, "clean.analyze")}
              </button>
            </div>
          </div>

          {detailedErrors.length > 0 && (
            <div
              className="oc-card p-3.5 flex items-start gap-2.5 text-xs"
              style={{ borderColor: "var(--oc-warn)", color: "var(--oc-warn)" }}
            >
              <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
              <div className="space-y-0.5">
                <div className="font-semibold">{tr(lang, "clean.partial_scan")}</div>
                {detailedErrors.slice(0, 5).map((e, i) => (
                  <div key={i}>• {e}</div>
                ))}
              </div>
            </div>
          )}

          {/* Unified Results Card */}
          <div className="oc-card overflow-hidden">
            <div
              className="px-4 py-3 border-b flex flex-wrap items-center justify-between gap-3"
              style={{ borderColor: "var(--oc-border)" }}
            >
              <div className="flex items-center gap-2 flex-1 min-w-[220px]">
                <div className="relative flex-1 max-w-sm">
                  <Search
                    className="w-3.5 h-3.5 absolute left-2.5 top-1/2 -translate-y-1/2"
                    style={{ color: "var(--oc-text-subtle)" }}
                  />
                  <input
                    ref={searchInputRef}
                    value={search}
                    onChange={(e) => setSearch(e.target.value)}
                    placeholder={tr(lang, "common.search")}
                    className="w-full h-8 pl-8 pr-3 rounded-[7px] text-xs border outline-none"
                    style={{
                      backgroundColor: "var(--oc-input)",
                      borderColor: "var(--oc-border)",
                      color: "var(--oc-text)",
                    }}
                  />
                </div>
                <select
                  value={riskFilter}
                  onChange={(e) => setRiskFilter(e.target.value as "ALL" | RiskLevel)}
                  className="h-8 px-2.5 rounded-[7px] text-xs border outline-none cursor-pointer"
                  style={{
                    backgroundColor: "var(--oc-input)",
                    borderColor: "var(--oc-border)",
                    color: "var(--oc-text)",
                  }}
                >
                  <option value="ALL">{tr(lang, "clean.all_risks")}</option>
                  <option value="Safe">{tr(lang, "risk.Safe")}</option>
                  <option value="Recommended">{tr(lang, "risk.Recommended")}</option>
                  <option value="ExpertOnly">{tr(lang, "risk.ExpertOnly")}</option>
                </select>
              </div>

              <div className="flex items-center gap-2">
                <button
                  type="button"
                  disabled={!filteredItems.length}
                  onClick={() =>
                    setSelectedIds((prev) => {
                      const next = new Set(prev);
                      filteredItems.forEach((i) => next.add(i.id));
                      return next;
                    })
                  }
                  className="oc-btn-secondary h-8 px-3 text-xs cursor-pointer"
                >
                  {tr(lang, "clean.select_visible")}
                </button>
                <button
                  type="button"
                  disabled={!selectedIds.size}
                  onClick={() => setSelectedIds(new Set())}
                  className="oc-btn-secondary h-8 px-3 text-xs cursor-pointer"
                >
                  {tr(lang, "common.clear")}
                </button>
                <button
                  type="button"
                  disabled={!detailedItems?.length}
                  onClick={() => void handleExportDetailed()}
                  className="oc-btn-secondary h-8 px-3 text-xs flex items-center gap-1.5 cursor-pointer"
                >
                  <Download className="w-3.5 h-3.5" />
                  JSON
                </button>
              </div>
            </div>

            {!detailedItems ? (
              <div className="py-12 text-center text-xs" style={{ color: "var(--oc-text-muted)" }}>
                {tr(lang, "clean.no_results")}
              </div>
            ) : filteredItems.length === 0 ? (
              <div className="py-12 text-center text-xs" style={{ color: "var(--oc-text-muted)" }}>
                {detailedItems.length === 0 ? tr(lang, "clean.none_found") : tr(lang, "clean.no_match")}
              </div>
            ) : (
              <div className="max-h-96 overflow-y-auto">
                <table className="w-full text-xs border-collapse">
                  <thead
                    className="sticky top-0 z-10 text-left border-b"
                    style={{
                      backgroundColor: "var(--oc-card-elevated)",
                      borderColor: "var(--oc-border)",
                      color: "var(--oc-text-muted)",
                    }}
                  >
                    <tr>
                      <th className="w-9 px-3.5 py-2"></th>
                      <th className="px-3 py-2 font-medium">{tr(lang, "common.path")}</th>
                      <th className="px-3 py-2 font-medium w-28">{tr(lang, "common.size")}</th>
                      <th className="px-3 py-2 font-medium w-24">{tr(lang, "common.risk")}</th>
                      <th className="w-10 px-2 py-2"></th>
                    </tr>
                  </thead>
                  <tbody>
                    {filteredItems.slice(0, 500).map((item) => {
                      const checked = selectedIds.has(item.id);
                      return (
                        <tr
                          key={item.id}
                          className="border-b last:border-b-0 oc-row-hover"
                          style={{ borderColor: "var(--oc-border)" }}
                        >
                          <td className="px-3.5 py-2">
                            <input
                              type="checkbox"
                              checked={checked}
                              onChange={() => {
                                setSelectedIds((prev) => {
                                  const next = new Set(prev);
                                  if (next.has(item.id)) next.delete(item.id);
                                  else next.add(item.id);
                                  return next;
                                });
                              }}
                              className="accent-[var(--oc-accent)]"
                            />
                          </td>
                          <td className="px-3 py-2 max-w-md">
                            <div className="font-mono text-[11.5px] truncate" title={item.path}>
                              {item.path}
                            </div>
                            <div className="text-[11px] truncate" style={{ color: "var(--oc-text-muted)" }}>
                              {item.description}
                            </div>
                          </td>
                          <td className="px-3 py-2 font-mono tabular-nums font-medium">
                            {formatBytes(item.size, lang)}
                          </td>
                          <td className="px-3 py-2">
                            <RiskBadge risk={item.risk_level} lang={lang} />
                          </td>
                          <td className="px-2 py-2 text-right">
                            <button
                              type="button"
                              title={tr(lang, "clean.reveal")}
                              onClick={() =>
                                api.revealInExplorer(item.path).catch((e) => onToast(String(e), "error"))
                              }
                              className="p-1.5 rounded-[6px] oc-row-hover cursor-pointer"
                              style={{ color: "var(--oc-text-muted)" }}
                            >
                              <FolderOpen className="w-3.5 h-3.5" />
                            </button>
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            )}

            <div
              className="px-4 py-3 border-t flex items-center justify-between"
              style={{ borderColor: "var(--oc-border)" }}
            >
              <span className="text-xs font-medium tabular-nums" style={{ color: "var(--oc-text-muted)" }}>
                {tr(lang, "clean.selected", {
                  n: selectedSummary.list.length,
                  size: formatBytes(selectedSummary.bytes, lang),
                })}
              </span>
              <button
                type="button"
                disabled={busy || selectedSummary.list.length === 0}
                onClick={() => setDetailedConfirmOpen(true)}
                className="oc-btn-primary h-8 px-4 text-xs cursor-pointer"
              >
                {tr(lang, "clean.clean")}
              </button>
            </div>
          </div>
        </div>
      )}

      <ConfirmCleanModal
        open={smartConfirmOpen}
        lang={lang}
        itemCount={smartTotals.count}
        totalBytes={smartTotals.bytes}
        onConfirm={(backup) => void runSmartClean(backup)}
        onCancel={() => setSmartConfirmOpen(false)}
      />

      <ConfirmCleanModal
        open={detailedConfirmOpen}
        lang={lang}
        itemCount={selectedSummary.list.length}
        totalBytes={selectedSummary.bytes}
        extraWarning={
          selectedSummary.list.some((i) => i.risk_level === "ExpertOnly")
            ? tr(lang, "clean.expert_warning")
            : null
        }
        onConfirm={(backup) => void runDetailedClean(backup)}
        onCancel={() => setDetailedConfirmOpen(false)}
      />
    </div>
  );
}
