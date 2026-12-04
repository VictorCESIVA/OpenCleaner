import { AlertTriangle, X } from "lucide-react";
import type { Language } from "../types/api";
import { tr } from "../lib/i18n";

interface ConfirmActionModalProps {
  open: boolean;
  lang: Language;
  title: string;
  message: string;
  warning?: string | null;
  confirmLabel: string;
  danger?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

export function ConfirmActionModal({
  open,
  lang,
  title,
  message,
  warning,
  confirmLabel,
  danger = false,
  onConfirm,
  onCancel,
}: ConfirmActionModalProps) {
  if (!open) return null;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-[2px] p-4">
      <div className="oc-card w-full max-w-md p-5 oc-animate-in" role="dialog" aria-modal="true">
        <div className="flex items-start justify-between gap-3 mb-2.5">
          <h2 className="text-[15px] font-semibold">{title}</h2>
          <button
            type="button"
            onClick={onCancel}
            className="p-1 rounded-[6px] oc-row-hover cursor-pointer"
            style={{ color: "var(--oc-text-muted)" }}
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <p className="text-xs leading-relaxed mb-4" style={{ color: "var(--oc-text-muted)" }}>
          {message}
        </p>

        {warning && (
          <div
            className="flex items-start gap-2.5 p-3 rounded-[7px] text-xs mb-4 border"
            style={{
              backgroundColor: danger ? "var(--oc-danger-bg)" : "var(--oc-warn-bg)",
              borderColor: danger ? "var(--oc-danger)" : "var(--oc-warn)",
              color: danger ? "var(--oc-danger)" : "var(--oc-warn)",
            }}
          >
            <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
            <span>{warning}</span>
          </div>
        )}

        <div className="flex items-center justify-end gap-2">
          <button
            type="button"
            onClick={onCancel}
            className="oc-btn-secondary h-8 px-3.5 text-xs cursor-pointer"
          >
            {tr(lang, "common.cancel")}
          </button>
          <button
            type="button"
            onClick={onConfirm}
            className="h-8 px-3.5 rounded-[7px] text-xs font-medium cursor-pointer transition-opacity hover:opacity-90"
            style={{
              backgroundColor: danger ? "var(--oc-danger)" : "var(--oc-accent)",
              color: danger ? "#ffffff" : "var(--oc-accent-fg)",
            }}
          >
            {confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}
