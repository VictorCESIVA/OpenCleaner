import {
  Copy,
  Shield,
  Rocket,
  PackageX,
  ArrowUpCircle,
  Flame,
  ChevronRight,
} from "lucide-react";
import type { AppUpdateInfo, Language } from "../types/api";
import { tr } from "../lib/i18n";
import { DuplicatesTool } from "./tools/DuplicatesTool";
import { PrivacyTool } from "./tools/PrivacyTool";
import { StartupTool } from "./tools/StartupTool";
import { UninstallTool } from "./tools/UninstallTool";
import { UpdatesTool } from "./tools/UpdatesTool";
import { ShredderTool } from "./tools/ShredderTool";

export type ToolId = "duplicates" | "privacy" | "startup" | "uninstall" | "updates" | "shredder";

interface ToolsHubViewProps {
  lang: Language;
  version: string;
  activeTool: ToolId | null;
  onSelectTool: (tool: ToolId | null) => void;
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

const TOOL_CARDS: Array<{
  id: ToolId;
  titleKey: string;
  descKey: string;
  icon: typeof Copy;
}> = [
  { id: "updates", titleKey: "nav.updates", descKey: "updates.subtitle", icon: ArrowUpCircle },
  { id: "startup", titleKey: "nav.startup", descKey: "startup.subtitle", icon: Rocket },
  { id: "uninstall", titleKey: "nav.uninstall", descKey: "uninstall.subtitle", icon: PackageX },
  { id: "duplicates", titleKey: "nav.duplicates", descKey: "dup.subtitle", icon: Copy },
  { id: "privacy", titleKey: "nav.privacy", descKey: "privacy.subtitle", icon: Shield },
  { id: "shredder", titleKey: "nav.shredder", descKey: "shredder.subtitle", icon: Flame },
];

export function ToolsHubView({
  lang,
  version,
  activeTool,
  onSelectTool,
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
}: ToolsHubViewProps) {
  if (!activeTool) {
    return (
      <div className="space-y-4 oc-animate-in">
        <div>
          <h1 className="text-[19px] font-semibold tracking-[-0.015em]">
            {tr(lang, "nav.tools")}
          </h1>
          <p className="text-xs mt-0.5" style={{ color: "var(--oc-text-muted)" }}>
            {tr(lang, "nav.tools_subtitle")}
          </p>
        </div>

        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3">
          {TOOL_CARDS.map((tool) => {
            const Icon = tool.icon;
            return (
              <button
                key={tool.id}
                type="button"
                onClick={() => onSelectTool(tool.id)}
                className="oc-card p-4 text-left transition-colors hover:border-[var(--oc-border-strong)] cursor-pointer group flex flex-col justify-between gap-3"
              >
                <div className="flex items-start justify-between gap-3">
                  <div
                    className="w-8 h-8 rounded-lg border flex items-center justify-center shrink-0"
                    style={{
                      backgroundColor: "var(--oc-card-elevated)",
                      borderColor: "var(--oc-border)",
                      color: "var(--oc-accent)",
                    }}
                  >
                    <Icon className="w-4 h-4" />
                  </div>
                  <ChevronRight className="w-4 h-4 opacity-40 group-hover:opacity-90 transition-opacity" />
                </div>
                <div>
                  <div className="font-semibold text-[14px]">{tr(lang, tool.titleKey)}</div>
                  <p className="text-xs mt-0.5 leading-relaxed" style={{ color: "var(--oc-text-muted)" }}>
                    {tr(lang, tool.descKey)}
                  </p>
                </div>
              </button>
            );
          })}
        </div>
      </div>
    );
  }

  const meta = TOOL_CARDS.find((t) => t.id === activeTool)!;

  return (
    <div className="space-y-4 oc-animate-in">
      <div>
        <h1 className="text-[19px] font-semibold tracking-[-0.015em]">
          {tr(lang, meta.titleKey)}
        </h1>
        <p className="text-xs mt-0.5" style={{ color: "var(--oc-text-muted)" }}>
          {tr(lang, meta.descKey)}
        </p>
      </div>

      {activeTool === "duplicates" && (
        <DuplicatesTool
          lang={lang}
          busy={busy}
          onStartBusy={onStartBusy}
          onEndBusy={onEndBusy}
          onToast={onToast}
        />
      )}
      {activeTool === "privacy" && (
        <PrivacyTool
          lang={lang}
          busy={busy}
          onStartBusy={onStartBusy}
          onEndBusy={onEndBusy}
          onToast={onToast}
        />
      )}
      {activeTool === "startup" && <StartupTool lang={lang} onToast={onToast} />}
      {activeTool === "uninstall" && <UninstallTool lang={lang} onToast={onToast} />}
      {activeTool === "updates" && (
        <UpdatesTool
          lang={lang}
          version={version}
          busy={busy}
          onStartBusy={onStartBusy}
          onEndBusy={onEndBusy}
          onToast={onToast}
          appUpdate={appUpdate}
          stagedUpdateDir={stagedUpdateDir}
          updateDownloading={updateDownloading}
          onSetAppUpdate={onSetAppUpdate}
          onDownloadAppUpdate={onDownloadAppUpdate}
          onInstallAppUpdate={onInstallAppUpdate}
        />
      )}
      {activeTool === "shredder" && (
        <ShredderTool
          lang={lang}
          busy={busy}
          onStartBusy={onStartBusy}
          onEndBusy={onEndBusy}
          onToast={onToast}
        />
      )}
    </div>
  );
}
