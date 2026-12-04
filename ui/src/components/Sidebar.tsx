import {
  ScanSearch,
  SlidersHorizontal,
  HeartPulse,
  HardDrive,
  RotateCcw,
  Settings,
  PanelLeftClose,
  PanelLeftOpen,
  Info,
  Copy,
  Shield,
  Rocket,
  PackageX,
  ArrowUpCircle,
  Flame,
} from "lucide-react";
import type { HealthQuickSnapshot, Language, SystemDriveInfo } from "../types/api";
import { tr } from "../lib/i18n";
import { formatBytes } from "../lib/format";
import { BrandLogo } from "./BrandLogo";
import type { ToolId } from "../views/ToolsHubView";

export type NavSection = "clean" | "health" | "disk" | "tools" | "restore" | "settings";

interface SidebarProps {
  lang: Language;
  version: string;
  activeSection: NavSection;
  cleanMode: "smart" | "detailed";
  activeTool: ToolId | null;
  collapsed: boolean;
  systemDrive: SystemDriveInfo | null;
  quickSnapshot: HealthQuickSnapshot | null;
  healthScore: number | null;
  appUpdateVersion?: string | null;
  onNavigate: (
    section: NavSection,
    tool?: ToolId | null,
    nextCleanMode?: "smart" | "detailed"
  ) => void;
  onToggleCollapse: () => void;
  onOpenAbout: () => void;
}

interface NavRowProps {
  label: string;
  icon: typeof ScanSearch;
  active: boolean;
  collapsed: boolean;
  badge?: string | null;
  badgeTone?: "neutral" | "ok" | "warn" | "danger";
  onClick: () => void;
}

function NavRow({
  label,
  icon: Icon,
  active,
  collapsed,
  badge,
  badgeTone = "neutral",
  onClick,
}: NavRowProps) {
  const badgeColor =
    badgeTone === "ok"
      ? "var(--oc-ok)"
      : badgeTone === "warn"
        ? "var(--oc-warn)"
        : badgeTone === "danger"
          ? "var(--oc-danger)"
          : "var(--oc-text-subtle)";

  return (
    <button
      type="button"
      onClick={onClick}
      title={collapsed ? label : undefined}
      className={`relative w-full h-8 flex items-center ${
        collapsed ? "justify-center px-0" : "justify-between gap-2 px-2.5"
      } rounded-[7px] text-[13px] font-medium transition-colors cursor-pointer oc-row-hover`}
      style={{
        backgroundColor: active ? "var(--oc-active-row)" : undefined,
        color: active ? "var(--oc-text)" : "var(--oc-text-muted)",
        boxShadow: active ? "var(--oc-inset-highlight)" : undefined,
      }}
    >
      {active && !collapsed && (
        <span
          className="absolute left-0 top-1.5 bottom-1.5 w-[2px] rounded-full"
          style={{ backgroundColor: "var(--oc-accent)" }}
        />
      )}
      <span className="flex items-center gap-2.5 min-w-0">
        <Icon
          className="w-[15px] h-[15px] shrink-0"
          strokeWidth={1.75}
          style={{ color: active ? "var(--oc-accent)" : "var(--oc-text-muted)" }}
        />
        {!collapsed && <span className="truncate">{label}</span>}
      </span>
      {!collapsed && badge && (
        <span
          className="text-[11px] font-mono tabular-nums shrink-0"
          style={{ color: active && badgeTone === "neutral" ? "var(--oc-text-muted)" : badgeColor }}
        >
          {badge}
        </span>
      )}
    </button>
  );
}

export function Sidebar({
  lang,
  version,
  activeSection,
  cleanMode,
  activeTool,
  collapsed,
  systemDrive,
  quickSnapshot,
  healthScore,
  appUpdateVersion,
  onNavigate,
  onToggleCollapse,
  onOpenAbout,
}: SidebarProps) {
  const memTotal = quickSnapshot?.total_memory_bytes ?? 0;
  const memAvail = quickSnapshot?.available_memory_bytes ?? 0;
  const memUsed = Math.max(0, memTotal - memAvail);
  const memPct = memTotal > 0 ? Math.round((memUsed / memTotal) * 100) : null;

  const drivePct =
    systemDrive && systemDrive.total_bytes > 0
      ? Math.round(((systemDrive.total_bytes - systemDrive.free_bytes) / systemDrive.total_bytes) * 100)
      : null;

  const healthTone =
    healthScore === null
      ? "neutral"
      : healthScore >= 80
        ? "ok"
        : healthScore >= 55
          ? "warn"
          : "danger";

  return (
    <aside
      className="shrink-0 flex flex-col border-r transition-[width] duration-150 select-none"
      style={{
        width: collapsed ? 64 : 244,
        backgroundColor: "var(--oc-sidebar)",
        borderColor: "var(--oc-border)",
      }}
    >
      {/* Top Brand Header */}
      <div
        className={`h-12 shrink-0 flex items-center border-b ${
          collapsed ? "justify-center px-2" : "justify-between px-3"
        }`}
        style={{ borderColor: "var(--oc-border)" }}
      >
        <div className="flex items-center gap-2.5 min-w-0">
          <BrandLogo size={28} />
          {!collapsed && (
            <div className="min-w-0 flex items-baseline gap-1.5">
              <span className="font-semibold text-[14px] tracking-[-0.01em] truncate">
                OpenCleaner
              </span>
              <span className="text-[11px] font-mono" style={{ color: "var(--oc-text-subtle)" }}>
                v{version}
              </span>
            </div>
          )}
        </div>
        {!collapsed && (
          <button
            type="button"
            onClick={onToggleCollapse}
            title={tr(lang, "nav.collapse")}
            className="p-1.5 rounded-[6px] oc-row-hover cursor-pointer"
            style={{ color: "var(--oc-text-muted)" }}
          >
            <PanelLeftClose className="w-3.5 h-3.5" strokeWidth={1.75} />
          </button>
        )}
      </div>

      {/* Direct Full-Hierarchy Navigation */}
      <div className="flex-1 overflow-y-auto px-2.5 py-3 space-y-4">
        {/* Group 1: Overview */}
        <div className="space-y-0.5">
          {!collapsed && (
            <div
              className="px-2.5 pb-1 text-[11px] font-medium"
              style={{ color: "var(--oc-text-subtle)" }}
            >
              {tr(lang, "nav.group_overview")}
            </div>
          )}
          <NavRow
            label={tr(lang, "nav.smart")}
            icon={ScanSearch}
            active={activeSection === "clean" && cleanMode === "smart"}
            collapsed={collapsed}
            onClick={() => onNavigate("clean", null, "smart")}
          />
          <NavRow
            label={tr(lang, "nav.clean")}
            icon={SlidersHorizontal}
            active={activeSection === "clean" && cleanMode === "detailed"}
            collapsed={collapsed}
            onClick={() => onNavigate("clean", null, "detailed")}
          />
          <NavRow
            label={tr(lang, "nav.health")}
            icon={HeartPulse}
            active={activeSection === "health"}
            collapsed={collapsed}
            badge={
              healthScore !== null
                ? `${healthScore}/100`
                : memPct !== null
                  ? `RAM ${memPct}%`
                  : null
            }
            badgeTone={healthTone}
            onClick={() => onNavigate("health")}
          />
          <div>
            <NavRow
              label={tr(lang, "nav.disk")}
              icon={HardDrive}
              active={activeSection === "disk"}
              collapsed={collapsed}
              badge={systemDrive ? formatBytes(systemDrive.free_bytes, lang) : null}
              onClick={() => onNavigate("disk")}
            />
            {!collapsed && drivePct !== null && (
              <div className="px-2.5 pt-1 pb-0.5">
                <div
                  className="h-[3px] w-full rounded-full overflow-hidden"
                  style={{ backgroundColor: "var(--oc-input)" }}
                >
                  <div
                    className="h-full rounded-full transition-all duration-300"
                    style={{
                      width: `${drivePct}%`,
                      backgroundColor: drivePct > 88 ? "var(--oc-danger)" : "var(--oc-accent)",
                    }}
                  />
                </div>
              </div>
            )}
          </div>
        </div>

        {/* Group 2: System Tools (all 6 tools 1 click away) */}
        <div className="space-y-0.5">
          {!collapsed && (
            <div
              className="px-2.5 pb-1 text-[11px] font-medium"
              style={{ color: "var(--oc-text-subtle)" }}
            >
              {tr(lang, "nav.group_tools")}
            </div>
          )}
          <NavRow
            label={tr(lang, "nav.updates")}
            icon={ArrowUpCircle}
            active={activeSection === "tools" && activeTool === "updates"}
            collapsed={collapsed}
            badge={appUpdateVersion ? `v${appUpdateVersion}` : null}
            badgeTone="ok"
            onClick={() => onNavigate("tools", "updates")}
          />
          <NavRow
            label={tr(lang, "nav.startup")}
            icon={Rocket}
            active={activeSection === "tools" && activeTool === "startup"}
            collapsed={collapsed}
            badge={
              quickSnapshot ? String(quickSnapshot.enabled_startup_count) : null
            }
            onClick={() => onNavigate("tools", "startup")}
          />
          <NavRow
            label={tr(lang, "nav.uninstall")}
            icon={PackageX}
            active={activeSection === "tools" && activeTool === "uninstall"}
            collapsed={collapsed}
            onClick={() => onNavigate("tools", "uninstall")}
          />
          <NavRow
            label={tr(lang, "nav.duplicates")}
            icon={Copy}
            active={activeSection === "tools" && activeTool === "duplicates"}
            collapsed={collapsed}
            onClick={() => onNavigate("tools", "duplicates")}
          />
          <NavRow
            label={tr(lang, "nav.privacy")}
            icon={Shield}
            active={activeSection === "tools" && activeTool === "privacy"}
            collapsed={collapsed}
            onClick={() => onNavigate("tools", "privacy")}
          />
          <NavRow
            label={tr(lang, "nav.shredder")}
            icon={Flame}
            active={activeSection === "tools" && activeTool === "shredder"}
            collapsed={collapsed}
            onClick={() => onNavigate("tools", "shredder")}
          />
        </div>

        {/* Group 3: Safety */}
        <div className="space-y-0.5">
          {!collapsed && (
            <div
              className="px-2.5 pb-1 text-[11px] font-medium"
              style={{ color: "var(--oc-text-subtle)" }}
            >
              {tr(lang, "nav.group_safety")}
            </div>
          )}
          <NavRow
            label={tr(lang, "nav.restore")}
            icon={RotateCcw}
            active={activeSection === "restore"}
            collapsed={collapsed}
            onClick={() => onNavigate("restore")}
          />
        </div>
      </div>

      {/* Bottom Telemetry Strip + Settings Dock */}
      <div className="p-2.5 space-y-2 border-t" style={{ borderColor: "var(--oc-border)" }}>
        {!collapsed && quickSnapshot && (
          <button
            type="button"
            onClick={() => onNavigate("health")}
            className="w-full px-2.5 py-2 rounded-[7px] border text-left space-y-1.5 oc-row-hover cursor-pointer"
            style={{
              backgroundColor: "var(--oc-card)",
              borderColor: "var(--oc-border)",
            }}
          >
            <div className="flex items-center justify-between text-[11px]">
              <span style={{ color: "var(--oc-text-muted)" }}>RAM</span>
              <span className="font-mono tabular-nums font-medium">
                {memPct ?? 0}% · {formatBytes(memUsed, lang)}
              </span>
            </div>
            <div
              className="h-[2px] w-full rounded-full overflow-hidden"
              style={{ backgroundColor: "var(--oc-input)" }}
            >
              <div
                className="h-full rounded-full transition-all duration-300"
                style={{
                  width: `${memPct ?? 0}%`,
                  backgroundColor: (memPct ?? 0) > 85 ? "var(--oc-warn)" : "var(--oc-accent)",
                }}
              />
            </div>
            <div className="flex items-center justify-between text-[11px] pt-0.5">
              <span style={{ color: "var(--oc-text-muted)" }}>{tr(lang, "health.recycle.title")}</span>
              <span className="font-mono tabular-nums" style={{ color: "var(--oc-text-muted)" }}>
                {formatBytes(quickSnapshot.recycle_bytes, lang)} · {quickSnapshot.recycle_items}
              </span>
            </div>
          </button>
        )}

        <div className="space-y-0.5">
          <NavRow
            label={tr(lang, "nav.settings")}
            icon={Settings}
            active={activeSection === "settings"}
            collapsed={collapsed}
            onClick={() => onNavigate("settings")}
          />

          <div
            className={`flex items-center ${
              collapsed ? "justify-center pt-1" : "justify-between px-1"
            }`}
          >
            <button
              type="button"
              onClick={onOpenAbout}
              title={tr(lang, "app.about")}
              className="flex items-center gap-2 h-7 px-1.5 rounded-[6px] text-[12px] oc-row-hover cursor-pointer"
              style={{ color: "var(--oc-text-subtle)" }}
            >
              <Info className="w-3.5 h-3.5 shrink-0" />
              {!collapsed && <span>{tr(lang, "app.about")}</span>}
            </button>
            {collapsed && (
              <button
                type="button"
                onClick={onToggleCollapse}
                title={tr(lang, "nav.expand")}
                className="p-1.5 rounded-[6px] oc-row-hover cursor-pointer"
                style={{ color: "var(--oc-text-muted)" }}
              >
                <PanelLeftOpen className="w-3.5 h-3.5" />
              </button>
            )}
          </div>
        </div>
      </div>
    </aside>
  );
}
