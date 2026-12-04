import { useCallback, useEffect, useRef, useState } from "react";
import { AlertTriangle, ArrowUpCircle, Download, Loader2, X } from "lucide-react";
import type {
  AppBootstrap,
  AppPreferences,
  AppUpdateInfo,
  HealthQuickSnapshot,
  ScheduleStatusDto,
} from "./types/api";
import { api, onJobProgress } from "./lib/tauri";
import { applyTheme, DEFAULT_ACCENT } from "./lib/theme";
import { tr } from "./lib/i18n";
import { Sidebar, type NavSection } from "./components/Sidebar";
import { Titlebar } from "./components/Titlebar";
import { ToastStack, type ToastItem } from "./components/ToastStack";
import { RecoveryModal } from "./components/RecoveryModal";
import { BrandLogo } from "./components/BrandLogo";
import { CleanHubView } from "./views/CleanHubView";
import { HealthView } from "./views/HealthView";
import { DiskSpaceView } from "./views/DiskSpaceView";
import { ToolsHubView, type ToolId } from "./views/ToolsHubView";
import { RestoreView } from "./views/RestoreView";
import { SettingsView } from "./views/SettingsView";

const DEFAULT_PREFS: AppPreferences = {
  language: "fr",
  dark_mode: true,
  accent: DEFAULT_ACCENT,
  accent_hex: null,
  low_space_threshold: 10,
  background_updates: false,
  exclusions: [],
  schedule: {
    enabled: false,
    time: "03:00",
    days: [true, true, true, true, true, false, false],
    low_risk_only: true,
    backup: true,
    plugin_ids: ["system.temp"],
  },
};

export function App() {
  const [bootstrap, setBootstrap] = useState<AppBootstrap | null>(null);
  const [prefs, setPrefs] = useState<AppPreferences>(DEFAULT_PREFS);
  const [scheduleStatus, setScheduleStatus] = useState<ScheduleStatusDto>({
    supported: true,
    task_exists: false,
    next_run: null,
    last_run_at: null,
    last_run_files: null,
    last_run_errors: null,
  });

  const [section, setSection] = useState<NavSection>("clean");
  const [cleanMode, setCleanMode] = useState<"smart" | "detailed">("smart");
  const [activeTool, setActiveTool] = useState<ToolId | null>(null);
  const [collapsed, setCollapsed] = useState(false);
  const [aboutOpen, setAboutOpen] = useState(false);

  const [quickSnapshot, setQuickSnapshot] = useState<HealthQuickSnapshot | null>(null);
  const [healthScore, setHealthScore] = useState<number | null>(null);

  const [busyLabel, setBusyLabel] = useState<string | null>(null);
  const [progress, setProgress] = useState(0);
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  const [journalNotice, setJournalNotice] = useState<string | null>(null);
  const [recoveryBusy, setRecoveryBusy] = useState(false);
  const [dismissLowSpace, setDismissLowSpace] = useState(false);

  const [appUpdate, setAppUpdate] = useState<AppUpdateInfo | null>(null);
  const [stagedUpdateDir, setStagedUpdateDir] = useState<string | null>(null);
  const [updateDownloading, setUpdateDownloading] = useState(false);
  const [updateDismissed, setUpdateDismissed] = useState(false);
  const updateDownloadingRef = useRef(false);

  const pushToast = useCallback(
    (message: string, kind: "info" | "success" | "error" = "info") => {
      const id = Date.now() + Math.floor(Math.random() * 1000);
      setToasts((prev) => [...prev.slice(-3), { id, message, kind }]);
      setTimeout(() => {
        setToasts((prev) => prev.filter((t) => t.id !== id));
      }, 4500);
    },
    []
  );

  const refreshSystemTelemetry = useCallback(() => {
    api
      .getSystemDriveInfo()
      .then((drive) => {
        setBootstrap((prev) => (prev ? { ...prev, system_drive: drive } : prev));
      })
      .catch(() => {});
    api.healthQuickSnapshot().then(setQuickSnapshot).catch(() => {});
  }, []);

  const handleDownloadAppUpdate = useCallback(
    async (info: AppUpdateInfo, silent = false) => {
      if (updateDownloadingRef.current) return;
      updateDownloadingRef.current = true;
      setUpdateDownloading(true);
      try {
        const dir = await api.appUpdateDownload(info);
        setStagedUpdateDir(dir);
        if (!silent) {
          pushToast(tr(prefs.language, "updates.self_downloaded"), "success");
        }
      } catch (err) {
        if (!silent) {
          pushToast(String(err), "error");
        }
      } finally {
        updateDownloadingRef.current = false;
        setUpdateDownloading(false);
      }
    },
    [prefs.language, pushToast]
  );

  const handleInstallAppUpdate = useCallback(
    async (dir: string) => {
      if (busyLabel !== null) return;
      try {
        await api.appUpdateInstall(dir);
      } catch (err) {
        pushToast(String(err), "error");
      }
    },
    [busyLabel, pushToast]
  );

  useEffect(() => {
    applyTheme(prefs.dark_mode, prefs.accent, prefs.language, prefs.accent_hex);
  }, [prefs.dark_mode, prefs.accent, prefs.language, prefs.accent_hex]);

  useEffect(() => {
    let cancelled = false;
    let startupTimer: ReturnType<typeof setTimeout> | null = null;

    api
      .getAppBootstrap()
      .then((data) => {
        if (cancelled) return;
        setBootstrap(data);
        setPrefs(data.preferences);
        setScheduleStatus(data.schedule_status);
        setJournalNotice(data.journal_notice);
        if (data.import_message) {
          pushToast(tr(data.preferences.language, data.import_message), "info");
        }

        startupTimer = setTimeout(() => {
          api
            .appUpdateCheck()
            .then((info) => {
              if (cancelled || !info) return;
              setAppUpdate(info);
              setStagedUpdateDir(info.staged_dir ?? null);
              if (data.preferences.background_updates && !info.staged_dir) {
                void handleDownloadAppUpdate(info, true);
              }
            })
            .catch(() => {
              // Startup update check fails silently when offline.
            });
        }, 1500);
      })
      .catch((err) => pushToast(String(err), "error"));

    api.healthQuickSnapshot().then(setQuickSnapshot).catch(() => {});

    const unlistenPromise = onJobProgress((ev) => setProgress(ev.progress));
    return () => {
      cancelled = true;
      if (startupTimer) clearTimeout(startupTimer);
      unlistenPromise.then((fn) => fn()).catch(() => {});
    };
  }, [pushToast, handleDownloadAppUpdate]);

  const updatePrefs = (next: AppPreferences) => {
    setPrefs(next);
    api.savePreferences(next).catch((err) => pushToast(String(err), "error"));
  };

  const navigate = useCallback(
    (
      nextSection: NavSection,
      tool?: ToolId | null,
      nextCleanMode?: "smart" | "detailed"
    ) => {
      setSection(nextSection);
      if (nextSection === "clean" && nextCleanMode) {
        setCleanMode(nextCleanMode);
      }
      if (nextSection === "tools") {
        setActiveTool(tool ?? null);
      } else {
        setActiveTool(null);
      }
    },
    []
  );

  const handleRunRecovery = async () => {
    setRecoveryBusy(true);
    try {
      const msg = await api.runRecovery();
      pushToast(msg, "success");
      setBootstrap((prev) => (prev ? { ...prev, unfinished_transactions: [] } : prev));
    } catch (err) {
      pushToast(String(err), "error");
    } finally {
      setRecoveryBusy(false);
    }
  };

  const lang = prefs.language;
  const sectionLabelKey: Record<NavSection, string> = {
    clean: "nav.clean_hub",
    health: "nav.health",
    disk: "nav.disk",
    tools: "nav.tools",
    restore: "nav.restore",
    settings: "nav.settings",
  };
  const breadcrumb =
    section === "clean"
      ? [tr(lang, "nav.clean_hub"), tr(lang, cleanMode === "smart" ? "nav.smart" : "nav.clean")]
      : section === "tools" && activeTool
        ? [tr(lang, "nav.tools"), tr(lang, `nav.${activeTool}`)]
        : [tr(lang, sectionLabelKey[section])];

  return (
    <div className="h-screen w-screen flex overflow-hidden">
      <Sidebar
        lang={lang}
        version={bootstrap?.version ?? "2.0.0"}
        activeSection={section}
        cleanMode={cleanMode}
        activeTool={activeTool}
        collapsed={collapsed}
        systemDrive={bootstrap?.system_drive ?? null}
        quickSnapshot={quickSnapshot}
        healthScore={healthScore}
        appUpdateVersion={appUpdate?.version ?? null}
        onNavigate={navigate}
        onToggleCollapse={() => setCollapsed((c) => !c)}
        onOpenAbout={() => setAboutOpen(true)}
      />

      <div className="flex-1 flex flex-col min-w-0">
        <Titlebar
          lang={lang}
          darkMode={prefs.dark_mode}
          breadcrumb={breadcrumb}
          busyLabel={busyLabel}
          progress={progress}
          systemDrive={bootstrap?.system_drive ?? null}
          quickSnapshot={quickSnapshot}
          onBreadcrumbClick={(idx) => {
            if (idx === 0 && section === "tools" && activeTool) {
              setActiveTool(null);
            } else if (idx === 0 && section === "clean") {
              setCleanMode("smart");
            }
          }}
          onToggleTheme={() => updatePrefs({ ...prefs, dark_mode: !prefs.dark_mode })}
          onCancelOperation={() => void api.cancelOperation()}
        />

        <main className="flex-1 overflow-y-auto p-5">
          <div className="max-w-[1360px] mx-auto space-y-4">
            {appUpdate && !updateDismissed && (
              <div
                className="rounded-lg border px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-3 text-xs"
                style={{
                  backgroundColor: "var(--oc-accent-soft)",
                  borderColor: "var(--oc-accent-border)",
                  color: "var(--oc-text)",
                }}
              >
                <div className="flex items-center gap-2.5 min-w-0">
                  {updateDownloading ? (
                    <Loader2
                      className="w-4 h-4 shrink-0 animate-spin"
                      style={{ color: "var(--oc-accent)" }}
                    />
                  ) : (
                    <ArrowUpCircle
                      className="w-4 h-4 shrink-0"
                      style={{ color: "var(--oc-accent)" }}
                    />
                  )}
                  <span className="font-medium truncate">
                    {updateDownloading
                      ? tr(lang, "updates.banner_downloading", { version: appUpdate.version })
                      : stagedUpdateDir
                        ? tr(lang, "updates.banner_ready", { version: appUpdate.version })
                        : tr(lang, "updates.banner_available", { version: appUpdate.version })}
                  </span>
                </div>

                <div className="flex items-center gap-2 shrink-0">
                  <button
                    type="button"
                    onClick={() => navigate("tools", "updates")}
                    className="oc-btn-secondary h-7 px-2.5 text-xs cursor-pointer"
                  >
                    {tr(lang, "updates.banner_view")}
                  </button>
                  {!stagedUpdateDir ? (
                    <button
                      type="button"
                      disabled={updateDownloading}
                      onClick={() => void handleDownloadAppUpdate(appUpdate)}
                      className="oc-btn-primary h-7 px-3 text-xs flex items-center gap-1.5 cursor-pointer"
                    >
                      <Download className="w-3 h-3" />
                      {tr(lang, "updates.self_download")}
                    </button>
                  ) : (
                    <button
                      type="button"
                      disabled={busyLabel !== null}
                      onClick={() => void handleInstallAppUpdate(stagedUpdateDir)}
                      className="oc-btn-primary h-7 px-3 text-xs cursor-pointer"
                    >
                      {tr(lang, "updates.self_install")}
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={() => setUpdateDismissed(true)}
                    className="p-1 rounded oc-row-hover cursor-pointer"
                    style={{ color: "var(--oc-text-muted)" }}
                  >
                    <X className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>
            )}

            {bootstrap?.low_space_alert && !dismissLowSpace && (
              <div
                className="rounded-lg border px-3.5 py-2.5 flex items-center justify-between gap-3 text-xs"
                style={{
                  backgroundColor: "var(--oc-warn-bg)",
                  borderColor: "var(--oc-warn)",
                  color: "var(--oc-warn)",
                }}
              >
                <div className="flex items-center gap-2.5">
                  <AlertTriangle className="w-4 h-4 shrink-0" />
                  <span className="font-medium">
                    {tr(lang, "banner.low_space", {
                      pct: Math.round(bootstrap.low_space_alert.free_percent),
                      drive: bootstrap.low_space_alert.drive,
                    })}
                  </span>
                </div>
                <button
                  type="button"
                  onClick={() => setDismissLowSpace(true)}
                  className="p-1 rounded oc-row-hover cursor-pointer"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>
            )}

            {section === "clean" && (
              <CleanHubView
                lang={lang}
                mode={cleanMode}
                onChangeMode={setCleanMode}
                systemDrive={bootstrap?.system_drive ?? null}
                pulse={quickSnapshot}
                busy={busyLabel !== null}
                onStartBusy={(label) => {
                  setProgress(0);
                  setBusyLabel(label);
                }}
                onEndBusy={() => {
                  setBusyLabel(null);
                  setProgress(0);
                }}
                onToast={pushToast}
                onRefreshDrive={refreshSystemTelemetry}
                onNavigate={navigate}
              />
            )}

            {section === "health" && (
              <HealthView
                lang={lang}
                busy={busyLabel !== null}
                onStartBusy={(label) => {
                  setProgress(0);
                  setBusyLabel(label);
                }}
                onEndBusy={() => {
                  setBusyLabel(null);
                  setProgress(0);
                }}
                onToast={pushToast}
                onScoreLoaded={setHealthScore}
                onNavigate={navigate}
              />
            )}

            {section === "disk" && (
              <DiskSpaceView
                lang={lang}
                busy={busyLabel !== null}
                onStartBusy={(label) => {
                  setProgress(0);
                  setBusyLabel(label);
                }}
                onEndBusy={() => {
                  setBusyLabel(null);
                  setProgress(0);
                }}
                onToast={pushToast}
              />
            )}

            {section === "tools" && (
              <ToolsHubView
                lang={lang}
                version={bootstrap?.version ?? "2.0.0"}
                activeTool={activeTool}
                onSelectTool={setActiveTool}
                busy={busyLabel !== null}
                onStartBusy={(label) => {
                  setProgress(0);
                  setBusyLabel(label);
                }}
                onEndBusy={() => {
                  setBusyLabel(null);
                  setProgress(0);
                }}
                onToast={pushToast}
                appUpdate={appUpdate}
                stagedUpdateDir={stagedUpdateDir}
                updateDownloading={updateDownloading}
                onSetAppUpdate={(info) => {
                  setAppUpdate(info);
                  setStagedUpdateDir(info?.staged_dir ?? null);
                  if (info) setUpdateDismissed(false);
                }}
                onDownloadAppUpdate={(info) => handleDownloadAppUpdate(info, false)}
                onInstallAppUpdate={handleInstallAppUpdate}
              />
            )}

            {section === "restore" && (
              <RestoreView
                lang={lang}
                busy={busyLabel !== null}
                onStartBusy={(label) => {
                  setProgress(0);
                  setBusyLabel(label);
                }}
                onEndBusy={() => {
                  setBusyLabel(null);
                  setProgress(0);
                }}
                onToast={pushToast}
              />
            )}

            {section === "settings" && (
              <SettingsView
                prefs={prefs}
                scheduleStatus={scheduleStatus}
                onChangePrefs={updatePrefs}
                onUpdateScheduleStatus={setScheduleStatus}
                onToast={pushToast}
              />
            )}
          </div>
        </main>
      </div>

      <ToastStack
        toasts={toasts}
        onDismiss={(id) => setToasts((prev) => prev.filter((t) => t.id !== id))}
      />

      <RecoveryModal
        lang={lang}
        journalNotice={journalNotice}
        unfinished={bootstrap?.unfinished_transactions ?? []}
        busy={recoveryBusy}
        onDismissNotice={() => setJournalNotice(null)}
        onRunRecovery={() => void handleRunRecovery()}
        onSkipRecovery={() =>
          setBootstrap((prev) => (prev ? { ...prev, unfinished_transactions: [] } : prev))
        }
      />

      {aboutOpen && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-[2px] p-4">
          <div className="oc-card w-full max-w-md p-5 oc-animate-in space-y-4">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-3">
                <BrandLogo size={34} />
                <div>
                  <h2 className="text-[15px] font-semibold">OpenCleaner</h2>
                  <div className="text-xs font-mono" style={{ color: "var(--oc-text-muted)" }}>
                    {tr(lang, "app.version", { version: bootstrap?.version ?? "2.0.0" })} · Tauri 2 + Rust
                  </div>
                </div>
              </div>
              <button
                type="button"
                onClick={() => setAboutOpen(false)}
                className="p-1 rounded-[6px] oc-row-hover cursor-pointer"
                style={{ color: "var(--oc-text-muted)" }}
              >
                <X className="w-4 h-4" />
              </button>
            </div>
            <p className="text-xs leading-relaxed" style={{ color: "var(--oc-text-muted)" }}>
              {tr(lang, "app.about.text")}
            </p>
            <div className="flex justify-end">
              <button
                type="button"
                onClick={() => setAboutOpen(false)}
                className="oc-btn-primary h-8 px-4 text-xs cursor-pointer"
              >
                {tr(lang, "common.close")}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
export default App;
