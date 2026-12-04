import { RotateCcw, FileWarning } from "lucide-react";
import type { Language, UnfinishedTransactionDto } from "../types/api";
import { tr } from "../lib/i18n";
import { formatDateTime } from "../lib/format";

interface RecoveryModalProps {
  lang: Language;
  journalNotice: string | null;
  unfinished: UnfinishedTransactionDto[];
  busy: boolean;
  onDismissNotice: () => void;
  onRunRecovery: () => void;
  onSkipRecovery: () => void;
}

export function RecoveryModal({
  lang,
  journalNotice,
  unfinished,
  busy,
  onDismissNotice,
  onRunRecovery,
  onSkipRecovery,
}: RecoveryModalProps) {
  if (journalNotice) {
    return (
      <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-[2px] p-4">
        <div className="oc-card w-full max-w-md p-5 oc-animate-in">
          <div className="flex items-center gap-2.5 mb-2.5">
            <FileWarning className="w-4 h-4" style={{ color: "var(--oc-warn)" }} />
            <h2 className="text-[15px] font-semibold">Journal de nettoyage</h2>
          </div>
          <p className="text-xs leading-relaxed mb-4" style={{ color: "var(--oc-text-muted)" }}>
            {journalNotice}
          </p>
          <div className="flex justify-end">
            <button
              type="button"
              onClick={onDismissNotice}
              className="oc-btn-primary h-8 px-4 text-xs cursor-pointer"
            >
              {tr(lang, "common.close")}
            </button>
          </div>
        </div>
      </div>
    );
  }

  if (unfinished.length === 0) return null;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-[2px] p-4">
      <div className="oc-card w-full max-w-md p-5 oc-animate-in">
        <div className="flex items-center gap-2.5 mb-2.5">
          <div
            className="w-8 h-8 rounded-lg border flex items-center justify-center"
            style={{
              backgroundColor: "var(--oc-warn-bg)",
              borderColor: "var(--oc-warn)",
              color: "var(--oc-warn)",
            }}
          >
            <RotateCcw className="w-4 h-4" />
          </div>
          <h2 className="text-[15px] font-semibold">{tr(lang, "recovery.title")}</h2>
        </div>

        <p className="text-xs leading-relaxed mb-3" style={{ color: "var(--oc-text-muted)" }}>
          {tr(lang, "recovery.message", { n: unfinished.length })}
        </p>

        <div
          className="rounded-lg border divide-y mb-4 max-h-36 overflow-y-auto"
          style={{ borderColor: "var(--oc-border)", backgroundColor: "var(--oc-input)" }}
        >
          {unfinished.map((tx) => (
            <div
              key={tx.id}
              className="px-3 py-2 text-xs flex items-center justify-between"
              style={{ borderColor: "var(--oc-border)" }}
            >
              <span className="font-mono text-[11px]" style={{ color: "var(--oc-text-muted)" }}>
                {tx.id.slice(0, 8)}
              </span>
              <span className="font-mono text-[11px]" style={{ color: "var(--oc-text-muted)" }}>
                {formatDateTime(tx.created_at, lang)} · {tx.operation_count} op.
              </span>
            </div>
          ))}
        </div>

        <div className="flex items-center justify-end gap-2">
          <button
            type="button"
            disabled={busy}
            onClick={onSkipRecovery}
            className="oc-btn-secondary h-8 px-3 text-xs cursor-pointer"
          >
            {tr(lang, "recovery.skip")}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={onRunRecovery}
            className="oc-btn-primary h-8 px-3.5 text-xs cursor-pointer"
          >
            {busy ? tr(lang, "common.loading") : tr(lang, "recovery.restore")}
          </button>
        </div>
      </div>
    </div>
  );
}
