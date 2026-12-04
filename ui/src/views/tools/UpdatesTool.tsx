import { useCallback, useEffect, useRef, useState } from "react";
import {
  RefreshCw,
  Download,
  ArrowUpCircle,
  Loader2,
  ChevronDown,
  ChevronRight,
  AlertTriangle,
  CheckCircle2,
} from "lucide-react";
import type {
  AppUpdateInfo,
  Language,
  WingetPackageUpdate,
  WingetUpgradeItem,
} from "../../types/api";
import { tr } from "../../lib/i18n";
import { api } from "../../lib/tauri";
import { ConfirmActionModal } from "../../components/ConfirmActionModal";
import { AppIcon } from "../../components/AppIcon";

interface Props {
  lang: Language;
  version: string;
  busy: boolean;
  onStartBusy: (label: string) => void;
  onEndBusy: () => void;
  onToast: (msg: string, kind?: "info" | "success" | "error") => void;
  appUpdate?: AppUpdateInfo | null;
  stagedUpdateDir?: string | null;
  updateDownloading?: boolean;
  onSetAppUpdate?: (info: AppUpdateInfo | null) => void;
  onDownloadAppUpdate?: (info: AppUpdateInfo) => Promise<void>;
  onInstallAppUpdate?: (dir: string) => Promise<void>;
}

export function UpdatesTool({
  lang,
  version,
  busy,
  onStartBusy,
  onEndBusy,
  onToast,
  appUpdate,
  stagedUpdateDir,
  updateDownloading,
  onSetAppUpdate,
  onDownloadAppUpdate,
  onInstallAppUpdate,
}: Props) {
  const [rows, setRows] = useState<WingetUpgradeItem[] | null>(null);
  const [warnings, setWarnings] = useState<string[]>([]);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [results, setResults] = useState<WingetPackageUpdate[]>([]);
  const [checkingLocal, setCheckingLocal] = useState(false);
  const [confirmIds, setConfirmIds] = useState<string[] | null>(null);
  const [showTechDetails, setShowTechDetails] = useState(false);

  const [localSelfInfo, setLocalSelfInfo] = useState<AppUpdateInfo | null>(null);
  const [selfChecking, setSelfChecking] = useState(false);
  const [selfChecked, setSelfChecked] = useState(false);
  const [localStagedDir, setLocalStagedDir] = useState<string | null>(null);
  const [localDownloading, setLocalDownloading] = useState(false);
  const autoCheckedRef = useRef(false);

  const activeUpdate = appUpdate !== undefined ? appUpdate : localSelfInfo;
  const activeStagedDir =
    stagedUpdateDir !== undefined
      ? stagedUpdateDir
      : (localStagedDir ?? activeUpdate?.staged_dir ?? null);
  const isDownloadingUpdate = updateDownloading ?? localDownloading;

  const checkWinget = useCallback(async () => {
    if (busy || checkingLocal) return;
    setResults([]);
    setWarnings([]);
    setCheckingLocal(true);
    onStartBusy(tr(lang, "updates.checking"));
    try {
      const list = await api.wingetCheck();
      setRows(list.items);
      setWarnings(list.warnings);
      setSelected(new Set(list.items.filter((i) => !i.has_unknown_version).map((i) => i.id)));
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setCheckingLocal(false);
      onEndBusy();
    }
  }, [busy, checkingLocal, lang, onStartBusy, onEndBusy, onToast]);

  useEffect(() => {
    if (!autoCheckedRef.current && !busy) {
      autoCheckedRef.current = true;
      void checkWinget();
    }
  }, [checkWinget, busy]);

  async function runWingetUpgrade(ids: string[]) {
    setConfirmIds(null);
    if (busy || !rows || ids.length === 0) return;
    const idSet = new Set(ids);
    const targets = rows
      .filter((r) => idSet.has(r.id))
      .map((r) => ({
        id: r.id,
        source: r.source || "winget",
        scope: "default",
        include_unknown: r.has_unknown_version,
      }));
    if (targets.length === 0) return;

    onStartBusy(tr(lang, "updates.installing"));
    try {
      const batch = await api.wingetUpgrade(targets);
      setResults(batch.packages);
      onToast(
        tr(lang, "updates.batch_result", {
          ok: batch.succeeded,
          failed: batch.failed,
          cancelled: batch.cancelled,
        }),
        batch.failed > 0 ? "info" : "success"
      );
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      onEndBusy();
    }
  }

  async function checkSelf() {
    setSelfChecking(true);
    try {
      const info = await api.appUpdateCheck();
      if (onSetAppUpdate) {
        onSetAppUpdate(info);
      } else {
        setLocalSelfInfo(info);
        setLocalStagedDir(info?.staged_dir ?? null);
      }
      setSelfChecked(true);
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setSelfChecking(false);
    }
  }

  async function downloadSelf() {
    if (!activeUpdate || isDownloadingUpdate) return;
    if (onDownloadAppUpdate) {
      await onDownloadAppUpdate(activeUpdate);
      return;
    }
    setLocalDownloading(true);
    onStartBusy(tr(lang, "updates.self_download"));
    try {
      const dir = await api.appUpdateDownload(activeUpdate);
      setLocalStagedDir(dir);
      onToast(tr(lang, "updates.self_downloaded"), "success");
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setLocalDownloading(false);
      onEndBusy();
    }
  }

  async function installSelf() {
    if (!activeStagedDir || busy) return;
    if (onInstallAppUpdate) {
      await onInstallAppUpdate(activeStagedDir);
      return;
    }
    try {
      await api.appUpdateInstall(activeStagedDir);
    } catch (err) {
      onToast(String(err), "error");
    }
  }

  const allIds = rows ? rows.map((r) => r.id) : [];

  return (
    <div className="space-y-4">
      {/* Unified Action Bar + Hairline Package List */}
      <div className="oc-card overflow-hidden">
        <div
          className="px-4 py-2.5 border-b flex flex-wrap items-center gap-2"
          style={{ borderColor: "var(--oc-border)" }}
        >
          <button
            type="button"
            disabled={busy || checkingLocal}
            onClick={() => void checkWinget()}
            className="oc-btn-secondary h-8 px-3 text-xs flex items-center gap-1.5 cursor-pointer"
          >
            {checkingLocal ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <RefreshCw className="w-3.5 h-3.5" />
            )}
            {tr(lang, "updates.check")}
          </button>

          <button
            type="button"
            disabled={!rows?.length}
            onClick={() => setSelected(new Set(allIds))}
            className="oc-btn-secondary h-8 px-3 text-xs cursor-pointer"
          >
            {tr(lang, "common.select_all")}
          </button>

          <button
            type="button"
            disabled={selected.size === 0}
            onClick={() => setSelected(new Set())}
            className="oc-btn-secondary h-8 px-3 text-xs cursor-pointer"
          >
            {tr(lang, "common.clear")}
          </button>

          <div className="flex-1" />

          <button
            type="button"
            disabled={busy || selected.size === 0}
            onClick={() => setConfirmIds(Array.from(selected))}
            className="oc-btn-primary h-8 px-3.5 text-xs cursor-pointer tabular-nums"
          >
            {tr(lang, "updates.update_selected")} ({selected.size})
          </button>

          <button
            type="button"
            disabled={busy || allIds.length === 0}
            onClick={() => setConfirmIds(allIds)}
            className="oc-btn-secondary h-8 px-3 text-xs cursor-pointer"
          >
            {tr(lang, "updates.update_all")}
          </button>
        </div>

        {!rows && checkingLocal ? (
          <div className="p-4 space-y-2">
            {Array.from({ length: 4 }).map((_, i) => (
              <div
                key={i}
                className="h-12 rounded-lg animate-pulse"
                style={{ backgroundColor: "var(--oc-card-elevated)" }}
              />
            ))}
          </div>
        ) : !rows || rows.length === 0 ? (
          <div className="py-12 text-center text-xs" style={{ color: "var(--oc-text-muted)" }}>
            {tr(lang, "updates.empty")}
          </div>
        ) : (
          <div
            className="divide-y max-h-[420px] overflow-y-auto"
            style={{ borderColor: "var(--oc-border)" }}
          >
            {rows.map((row) => {
              const checked = selected.has(row.id);
              const res = results.find((r) => r.id === row.id);
              return (
                <label
                  key={row.id}
                  className="px-4 py-2.5 flex items-center justify-between gap-4 text-xs cursor-pointer oc-row-hover"
                  style={{
                    backgroundColor: checked ? "var(--oc-active-row)" : undefined,
                    borderColor: "var(--oc-border)",
                  }}
                >
                  <div className="flex items-center gap-3 min-w-0">
                    <input
                      type="checkbox"
                      checked={checked}
                      onChange={() =>
                        setSelected((prev) => {
                          const next = new Set(prev);
                          if (next.has(row.id)) next.delete(row.id);
                          else next.add(row.id);
                          return next;
                        })
                      }
                      className="accent-[var(--oc-accent)]"
                    />
                    <AppIcon name={row.name} src={row.icon_data_url} size={32} />
                    <div className="min-w-0">
                      <div className="font-medium text-[13px] truncate">{row.name}</div>
                      <div
                        className="font-mono text-[11px] truncate"
                        style={{ color: "var(--oc-text-subtle)" }}
                      >
                        {row.id}
                      </div>
                    </div>
                  </div>

                  <div className="flex items-center gap-3 shrink-0">
                    <div className="flex items-center gap-1.5 font-mono text-[11px] tabular-nums">
                      <span
                        className="px-1.5 py-0.5 rounded-[5px] border"
                        style={{
                          backgroundColor: "var(--oc-input)",
                          borderColor: "var(--oc-border)",
                          color: "var(--oc-text-muted)",
                        }}
                      >
                        {row.current_version}
                      </span>
                      <span style={{ color: "var(--oc-text-subtle)" }}>→</span>
                      <span
                        className="px-1.5 py-0.5 rounded-[5px] border font-medium"
                        style={{
                          backgroundColor: "var(--oc-accent-soft)",
                          borderColor: "var(--oc-accent-border)",
                          color: "var(--oc-accent)",
                        }}
                      >
                        {row.available_version}
                      </span>
                    </div>

                    <span
                      className="px-2 py-0.5 rounded-[5px] text-[11px] font-medium"
                      style={{
                        backgroundColor: "var(--oc-input)",
                        color: "var(--oc-text-muted)",
                      }}
                    >
                      {row.source || "winget"}
                    </span>

                    <div className="w-24 text-right font-medium">
                      {res ? (
                        <span
                          className="inline-flex items-center gap-1"
                          style={{
                            color:
                              res.phase === "succeeded"
                                ? "var(--oc-ok)"
                                : res.phase === "failed"
                                  ? "var(--oc-danger)"
                                  : "var(--oc-text-muted)",
                          }}
                        >
                          <CheckCircle2 className="w-3.5 h-3.5" />
                          {res.phase}
                        </span>
                      ) : row.has_unknown_version ? (
                        <span className="inline-flex items-center gap-1" style={{ color: "var(--oc-warn)" }}>
                          <AlertTriangle className="w-3.5 h-3.5" />
                          {tr(lang, "updates.unknown_ver")}
                        </span>
                      ) : (
                        <span style={{ color: "var(--oc-text-subtle)" }}>{tr(lang, "updates.ready")}</span>
                      )}
                    </div>
                  </div>
                </label>
              );
            })}
          </div>
        )}
      </div>

      {/* Technical Details */}
      {(warnings.length > 0 || results.length > 0) && (
        <div className="oc-card p-3.5 space-y-2">
          <button
            type="button"
            onClick={() => setShowTechDetails((v) => !v)}
            className="flex items-center gap-2 text-xs font-medium cursor-pointer"
          >
            {showTechDetails ? (
              <ChevronDown className="w-3.5 h-3.5" />
            ) : (
              <ChevronRight className="w-3.5 h-3.5" />
            )}
            {tr(lang, "updates.technical_details")}
          </button>
          {showTechDetails && (
            <div
              className="text-[11px] font-mono space-y-1 max-h-36 overflow-y-auto pt-1"
              style={{ color: "var(--oc-text-muted)" }}
            >
              {warnings.map((w, i) => (
                <div key={`w-${i}`}>• {w}</div>
              ))}
              {results.map((r, i) => (
                <div key={`r-${i}`}>
                  • {r.id}: {r.phase} (exit {r.exit_code}) {r.message ?? ""}
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {/* Bottom Summary & OpenCleaner Self-Update */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-4 items-start">
        <div className="oc-card p-4 flex flex-col justify-center">
          <div className="font-medium text-xs tabular-nums">
            {tr(lang, "updates.selection_count", {
              selected: selected.size,
              total: allIds.length,
            })}
          </div>
          <div className="text-xs mt-0.5 tabular-nums" style={{ color: "var(--oc-text-muted)" }}>
            {tr(lang, "updates.available_count", { total: allIds.length })}
          </div>
        </div>

        <div className="oc-card p-4 space-y-2.5">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <h3 className="font-medium text-xs">{tr(lang, "updates.self_title")}</h3>
              <p className="text-[11px]" style={{ color: "var(--oc-text-muted)" }}>
                {tr(lang, "updates.self_current_version", { version })} · {tr(lang, "updates.never_auto")}
              </p>
            </div>
            <button
              type="button"
              disabled={selfChecking}
              onClick={() => void checkSelf()}
              className="oc-btn-secondary h-8 px-3 text-xs flex items-center gap-1.5 cursor-pointer"
            >
              {selfChecking ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <ArrowUpCircle className="w-3.5 h-3.5" />
              )}
              {tr(lang, "updates.self_check")}
            </button>
          </div>

          {selfChecked && !activeUpdate && (
            <div className="text-xs" style={{ color: "var(--oc-ok)" }}>
              {tr(lang, "updates.self_current")}
            </div>
          )}

          {activeUpdate && (
            <div
              className="p-3 rounded-lg border space-y-2.5"
              style={{
                backgroundColor: "var(--oc-card-elevated)",
                borderColor: "var(--oc-accent-border)",
              }}
            >
              <div className="flex items-center justify-between gap-2">
                <div className="text-xs font-medium">
                  {tr(lang, "updates.self_found", { version: activeUpdate.version })}
                </div>
                {activeStagedDir && (
                  <span
                    className="px-1.5 py-0.5 rounded-[5px] text-[10.5px] font-medium"
                    style={{ backgroundColor: "var(--oc-ok-bg)", color: "var(--oc-ok)" }}
                  >
                    SHA-256 OK
                  </span>
                )}
              </div>

              {activeUpdate.notes.trim() && (
                <div
                  className="text-[11px] font-mono whitespace-pre-wrap max-h-28 overflow-y-auto p-2 rounded-[6px] border"
                  style={{
                    backgroundColor: "var(--oc-input)",
                    borderColor: "var(--oc-border)",
                    color: "var(--oc-text-muted)",
                  }}
                >
                  {activeUpdate.notes.trim()}
                </div>
              )}

              <div className="flex items-center gap-2">
                {!activeStagedDir ? (
                  <button
                    type="button"
                    disabled={isDownloadingUpdate}
                    onClick={() => void downloadSelf()}
                    className="oc-btn-primary h-8 px-3.5 text-xs flex items-center gap-1.5 cursor-pointer"
                  >
                    {isDownloadingUpdate ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    ) : (
                      <Download className="w-3.5 h-3.5" />
                    )}
                    {tr(lang, "updates.self_download")}
                  </button>
                ) : (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void installSelf()}
                    className="oc-btn-primary h-8 px-3.5 text-xs cursor-pointer"
                  >
                    {tr(lang, "updates.self_install")}
                  </button>
                )}
              </div>
            </div>
          )}
        </div>
      </div>

      <ConfirmActionModal
        open={confirmIds !== null}
        lang={lang}
        title={tr(lang, "updates.confirm_title")}
        message={tr(lang, "updates.confirm", { n: confirmIds?.length ?? 0 })}
        warning={tr(lang, "updates.elevation_hint")}
        confirmLabel={tr(lang, "updates.update_selected")}
        onConfirm={() => confirmIds && void runWingetUpgrade(confirmIds)}
        onCancel={() => setConfirmIds(null)}
      />
    </div>
  );
}
