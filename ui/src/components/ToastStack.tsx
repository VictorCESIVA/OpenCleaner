import { CheckCircle2, AlertCircle, Info, X } from "lucide-react";

export interface ToastItem {
  id: number;
  message: string;
  kind: "info" | "success" | "error";
}

export function ToastStack({
  toasts,
  onDismiss,
}: {
  toasts: ToastItem[];
  onDismiss: (id: number) => void;
}) {
  if (toasts.length === 0) return null;

  return (
    <div className="fixed bottom-4 right-4 z-50 flex flex-col gap-2 max-w-md pointer-events-none">
      {toasts.map((t) => (
        <div
          key={t.id}
          className="oc-card px-3.5 py-2.5 flex items-center gap-2.5 text-xs pointer-events-auto oc-animate-in"
          style={{
            borderColor:
              t.kind === "error"
                ? "var(--oc-danger)"
                : t.kind === "success"
                  ? "var(--oc-accent-border)"
                  : "var(--oc-border-strong)",
          }}
        >
          {t.kind === "success" && (
            <CheckCircle2 className="w-4 h-4 shrink-0" style={{ color: "var(--oc-ok)" }} />
          )}
          {t.kind === "error" && (
            <AlertCircle className="w-4 h-4 shrink-0" style={{ color: "var(--oc-danger)" }} />
          )}
          {t.kind === "info" && (
            <Info className="w-4 h-4 shrink-0" style={{ color: "var(--oc-accent)" }} />
          )}
          <span className="flex-1 text-xs">{t.message}</span>
          <button
            type="button"
            onClick={() => onDismiss(t.id)}
            className="p-0.5 rounded-[5px] oc-row-hover cursor-pointer"
            style={{ color: "var(--oc-text-muted)" }}
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      ))}
    </div>
  );
}
