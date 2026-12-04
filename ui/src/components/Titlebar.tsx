import { useEffect, useState } from "react";
import { Minus, Moon, Square, Copy, Sun, X, Loader2 } from "lucide-react";
import type { HealthQuickSnapshot, Language, SystemDriveInfo } from "../types/api";
import { tr } from "../lib/i18n";
import { windowControls } from "../lib/tauri";

interface TitlebarProps {
  lang: Language;
  darkMode: boolean;
  breadcrumb: string[];
  busyLabel: string | null;
  progress: number;
  systemDrive: SystemDriveInfo | null;
  quickSnapshot: HealthQuickSnapshot | null;
  onBreadcrumbClick?: (index: number) => void;
  onToggleTheme: () => void;
  onCancelOperation: () => void;
}

export function Titlebar({
  lang,
  darkMode,
  breadcrumb,
  busyLabel,
  progress,
  systemDrive,
  quickSnapshot,
  onBreadcrumbClick,
  onToggleTheme,
  onCancelOperation,
}: TitlebarProps) {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    windowControls.isMaximized().then(setMaximized).catch(() => {});
  }, []);

  const handleToggleMax = async () => {
    try {
      await windowControls.toggleMaximize();
      setMaximized(await windowControls.isMaximized());
    } catch {
      // ignore outside Tauri
    }
  };

  const memTotal = quickSnapshot?.total_memory_bytes ?? 0;
  const memUsed = Math.max(0, memTotal - (quickSnapshot?.available_memory_bytes ?? 0));
  const memPct = memTotal > 0 ? Math.round((memUsed / memTotal) * 100) : null;
  const drivePct =
    systemDrive && systemDrive.total_bytes > 0
      ? Math.round(((systemDrive.total_bytes - systemDrive.free_bytes) / systemDrive.total_bytes) * 100)
      : null;

  return (
    <header
      data-tauri-drag-region
      className="h-10 shrink-0 flex items-center justify-between pl-4 border-b select-none"
      style={{
        backgroundColor: "var(--oc-sidebar)",
        borderColor: "var(--oc-border)",
      }}
    >
      <div data-tauri-drag-region className="flex items-center gap-1.5 text-xs min-w-0">
        <span style={{ color: "var(--oc-text-subtle)" }}>{tr(lang, "nav.workspace")}</span>
        {breadcrumb.map((part, idx) => {
          const isLast = idx === breadcrumb.length - 1;
          const clickable = !isLast && onBreadcrumbClick;
          return (
            <span key={`${part}-${idx}`} className="flex items-center gap-1.5 min-w-0">
              <span style={{ color: "var(--oc-border-strong)" }}>/</span>
              {clickable ? (
                <button
                  type="button"
                  onClick={() => onBreadcrumbClick(idx)}
                  className="truncate font-medium hover:underline cursor-pointer"
                  style={{ color: "var(--oc-text-muted)" }}
                >
                  {part}
                </button>
              ) : (
                <span
                  className="truncate font-medium"
                  style={{
                    color: isLast ? "var(--oc-text)" : "var(--oc-text-muted)",
                  }}
                >
                  {part}
                </span>
              )}
            </span>
          );
        })}
      </div>

      <div className="flex items-center h-full">
        {busyLabel ? (
          <div
            className="flex items-center gap-2 px-2.5 py-1 mr-2 rounded-md text-xs border"
            style={{
              backgroundColor: "var(--oc-card)",
              borderColor: "var(--oc-border-strong)",
              color: "var(--oc-text)",
            }}
          >
            <Loader2 className="w-3 h-3 animate-spin" style={{ color: "var(--oc-accent)" }} />
            <span className="font-medium">{busyLabel}</span>
            {progress > 0 && progress < 1 && (
              <span className="font-mono tabular-nums" style={{ color: "var(--oc-text-muted)" }}>
                {Math.round(progress * 100)}%
              </span>
            )}
            <button
              type="button"
              onClick={onCancelOperation}
              className="ml-0.5 px-1.5 py-0.5 rounded-[5px] text-[11px] font-medium oc-row-hover cursor-pointer border"
              style={{
                borderColor: "var(--oc-border)",
                color: "var(--oc-text-muted)",
              }}
            >
              {tr(lang, "common.cancel")}
            </button>
          </div>
        ) : (
          (memPct !== null || drivePct !== null) && (
            <div
              data-tauri-drag-region
              className="hidden sm:flex items-center gap-3 mr-3 text-[11px] font-mono tabular-nums"
              style={{ color: "var(--oc-text-subtle)" }}
            >
              {memPct !== null && <span>RAM {memPct}%</span>}
              {drivePct !== null && (
                <span>
                  {systemDrive?.drive.replace("\\", "")} {drivePct}%
                </span>
              )}
            </div>
          )
        )}

        <button
          type="button"
          onClick={onToggleTheme}
          title={tr(lang, "theme.toggle")}
          aria-label={tr(lang, "theme.toggle")}
          className="w-7 h-7 mr-1.5 rounded-[6px] flex items-center justify-center border oc-row-hover cursor-pointer"
          style={{
            backgroundColor: "var(--oc-card)",
            borderColor: "var(--oc-border)",
            color: "var(--oc-text-muted)",
          }}
        >
          {darkMode ? <Sun className="w-3.5 h-3.5" /> : <Moon className="w-3.5 h-3.5" />}
        </button>

        <div className="flex items-center h-full">
          <button
            type="button"
            onClick={() => windowControls.minimize().catch(() => {})}
            aria-label="Minimize"
            className="w-10 h-full flex items-center justify-center oc-row-hover cursor-pointer"
            style={{ color: "var(--oc-text-muted)" }}
          >
            <Minus className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={handleToggleMax}
            aria-label="Maximize"
            className="w-10 h-full flex items-center justify-center oc-row-hover cursor-pointer"
            style={{ color: "var(--oc-text-muted)" }}
          >
            {maximized ? <Copy className="w-3 h-3" /> : <Square className="w-3 h-3" />}
          </button>
          <button
            type="button"
            onClick={() => windowControls.close().catch(() => {})}
            aria-label="Close"
            className="w-10 h-full flex items-center justify-center hover:bg-red-600 hover:text-white transition-colors cursor-pointer"
            style={{ color: "var(--oc-text-muted)" }}
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>
    </header>
  );
}
