import { ShieldCheck, AlertTriangle, X } from "lucide-react";
import type { Language } from "../types/api";
import { tr } from "../lib/i18n";
import { formatBytes } from "../lib/format";

interface ConfirmCleanModalProps {
  open: boolean;
  lang: Language;
  itemCount: number;
  totalBytes: number;
  extraWarning?: string | null;
  onConfirm: (createBackup: boolean) => void;
  onCancel: () => void;
}

export function ConfirmCleanModal({
  open,
  lang,
  itemCount,
  totalBytes,
  extraWarning,
  onConfirm,
  onCancel,
}: ConfirmCleanModalProps) {
  if (!open) return null;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-[2px] p-4">
      <div
        className="oc-card w-full max-w-md p-5 oc-animate-in"
        role="dialog"
        aria-modal="true"
      >
        <div className="flex items-start justify-between gap-3 mb-3">
          <div className="flex items-center gap-2.5">
            <div
              className="w-8 h-8 rounded-lg border flex items-center justify-center shrink-0"
              style={{
                backgroundColor: "var(--oc-card-elevated)",
                borderColor: "var(--oc-border)",
                color: "var(--oc-accent)",
              }}
            >
              <ShieldCheck className="w-4 h-4" />
            </div>
            <h2 className="text-[15px] font-semibold">{tr(lang, "clean.confirm_title")}</h2>
          </div>
          <button
            type="button"
            onClick={onCancel}
            className="p-1 rounded-[6px] oc-row-hover cursor-pointer"
            style={{ color: "var(--oc-text-muted)" }}
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <p className="text-xs leading-relaxed mb-3.5" style={{ color: "var(--oc-text-muted)" }}>
          {tr(lang, "clean.confirm_text", {
            n: itemCount,
            size: formatBytes(totalBytes, lang),
          })}
        </p>

        {extraWarning && (
          <div
            className="flex items-start gap-2.5 p-3 rounded-[7px] text-xs mb-3 border"
            style={{
              backgroundColor: "var(--oc-warn-bg)",
              borderColor: "var(--oc-warn)",
              color: "var(--oc-warn)",
            }}
          >
            <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
            <span>{extraWarning}</span>
          </div>
        )}

        <div
          className="flex items-start gap-2.5 p-3 rounded-[7px] text-xs mb-4 border"
          style={{
            backgroundColor: "var(--oc-danger-bg)",
            borderColor: "var(--oc-danger)",
            color: "var(--oc-danger)",
          }}
        >
          <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
          <span>{tr(lang, "clean.permanent_warning")}</span>
        </div>

        <div className="space-y-2">
          <button
            type="button"
            onClick={() => onConfirm(true)}
            className="oc-btn-primary w-full h-9 px-4 text-xs flex items-center justify-center gap-2 cursor-pointer"
          >
            <ShieldCheck className="w-4 h-4" />
            {tr(lang, "clean.confirm_backup")}
          </button>

          <div className="grid grid-cols-2 gap-2">
            <button
              type="button"
              onClick={() => onConfirm(false)}
              className="oc-btn-secondary h-8 px-3 text-xs cursor-pointer"
              style={{ color: "var(--oc-danger)" }}
            >
              {tr(lang, "clean.confirm_nobackup")}
            </button>
            <button
              type="button"
              onClick={onCancel}
              className="oc-btn-secondary h-8 px-3 text-xs cursor-pointer"
            >
              {tr(lang, "common.cancel")}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
