import { useState } from "react";
import { Flame, Plus, Trash2, AlertTriangle, Loader2 } from "lucide-react";
import type { Language } from "../../types/api";
import { tr } from "../../lib/i18n";
import { api, pickFiles } from "../../lib/tauri";
import { ConfirmActionModal } from "../../components/ConfirmActionModal";

interface Props {
  lang: Language;
  busy: boolean;
  onStartBusy: (label: string) => void;
  onEndBusy: () => void;
  onToast: (msg: string, kind?: "info" | "success" | "error") => void;
}

export function ShredderTool({ lang, busy, onStartBusy, onEndBusy, onToast }: Props) {
  const [paths, setPaths] = useState<string[]>([]);
  const [passes, setPasses] = useState(3);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [skipped, setSkipped] = useState<string[]>([]);

  async function addFiles() {
    try {
      const picked = await pickFiles(tr(lang, "shredder.path"));
      if (picked.length) {
        setPaths((prev) => Array.from(new Set([...prev, ...picked])));
      }
    } catch (err) {
      onToast(String(err), "error");
    }
  }

  async function runShred() {
    setConfirmOpen(false);
    if (busy || paths.length === 0) return;
    setSkipped([]);
    onStartBusy(tr(lang, "shredder.shred"));
    try {
      const outcome = await api.shredFiles(paths, passes);
      onToast(tr(lang, "shredder.done", { n: outcome.deleted }), "success");
      setSkipped(outcome.skipped);
      setPaths([]);
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      onEndBusy();
    }
  }

  return (
    <div className="space-y-3">
      <div
        className="rounded-lg border px-3.5 py-2.5 flex items-start gap-2.5 text-xs"
        style={{
          backgroundColor: "var(--oc-warn-bg)",
          borderColor: "var(--oc-warn)",
          color: "var(--oc-warn)",
        }}
      >
        <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
        <div className="space-y-0.5">
          <div>{tr(lang, "shredder.warn_ssd")}</div>
          <div className="font-semibold">{tr(lang, "shredder.warn_backup")}</div>
        </div>
      </div>

      <div className="oc-card overflow-hidden">
        <div
          className="px-4 py-3 border-b flex flex-wrap items-center justify-between gap-3"
          style={{ borderColor: "var(--oc-border)" }}
        >
          <div className="flex items-center gap-2.5">
            <span className="text-xs font-medium">{tr(lang, "shredder.passes")} :</span>
            <div className="flex gap-1">
              {[1, 3, 5, 7].map((p) => (
                <button
                  key={p}
                  type="button"
                  onClick={() => setPasses(p)}
                  className="w-7 h-7 rounded-[6px] text-xs font-mono font-medium cursor-pointer border"
                  style={{
                    backgroundColor: passes === p ? "var(--oc-active-row)" : "var(--oc-input)",
                    color: passes === p ? "var(--oc-text)" : "var(--oc-text-muted)",
                    borderColor: passes === p ? "var(--oc-accent)" : "var(--oc-border)",
                  }}
                >
                  {p}
                </button>
              ))}
            </div>
          </div>

          <button
            type="button"
            onClick={() => void addFiles()}
            className="oc-btn-secondary h-8 px-3 text-xs flex items-center gap-1.5 cursor-pointer"
          >
            <Plus className="w-3.5 h-3.5" />
            {tr(lang, "shredder.add_files")}
          </button>
        </div>

        <div className="divide-y max-h-64 overflow-y-auto" style={{ borderColor: "var(--oc-border)" }}>
          {paths.length === 0 ? (
            <div className="py-12 text-center text-xs" style={{ color: "var(--oc-text-muted)" }}>
              {tr(lang, "shredder.path")}
            </div>
          ) : (
            paths.map((p) => (
              <div
                key={p}
                className="px-4 py-2 flex items-center justify-between gap-3 text-xs oc-row-hover"
                style={{ borderColor: "var(--oc-border)" }}
              >
                <span className="font-mono text-[11.5px] truncate">{p}</span>
                <button
                  type="button"
                  onClick={() => setPaths((prev) => prev.filter((x) => x !== p))}
                  className="p-1 rounded-[5px] oc-row-hover cursor-pointer"
                  style={{ color: "var(--oc-text-muted)" }}
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              </div>
            ))
          )}
        </div>

        {skipped.length > 0 && (
          <div
            className="px-4 py-2.5 border-t text-xs space-y-1"
            style={{ borderColor: "var(--oc-border)", color: "var(--oc-warn)" }}
          >
            <div className="font-semibold">{tr(lang, "shredder.skipped")} :</div>
            {skipped.map((s, i) => (
              <div key={i} className="font-mono text-[11px]">
                • {s}
              </div>
            ))}
          </div>
        )}

        <div
          className="px-4 py-3 border-t flex justify-end"
          style={{ borderColor: "var(--oc-border)" }}
        >
          <button
            type="button"
            disabled={busy || paths.length === 0}
            onClick={() => setConfirmOpen(true)}
            className="h-8 px-4 rounded-[7px] text-xs font-medium flex items-center gap-1.5 cursor-pointer disabled:opacity-45"
            style={{ backgroundColor: "var(--oc-danger)", color: "#ffffff" }}
          >
            {busy ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Flame className="w-3.5 h-3.5" />
            )}
            {tr(lang, "shredder.shred")}
          </button>
        </div>
      </div>

      <ConfirmActionModal
        open={confirmOpen}
        lang={lang}
        title={tr(lang, "shredder.title")}
        message={tr(lang, "shredder.confirm", { n: paths.length, passes })}
        warning={tr(lang, "shredder.warn_backup")}
        confirmLabel={tr(lang, "shredder.shred")}
        danger
        onConfirm={() => void runShred()}
        onCancel={() => setConfirmOpen(false)}
      />
    </div>
  );
}
