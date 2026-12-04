import { useMemo, useState } from "react";
import { Shield, Loader2, FolderOpen } from "lucide-react";
import type { CleanableItem, Language } from "../../types/api";
import { tr } from "../../lib/i18n";
import { formatBytes } from "../../lib/format";
import { api } from "../../lib/tauri";
import { ConfirmCleanModal } from "../../components/ConfirmCleanModal";

interface Props {
  lang: Language;
  busy: boolean;
  onStartBusy: (label: string) => void;
  onEndBusy: () => void;
  onToast: (msg: string, kind?: "info" | "success" | "error") => void;
}

export function PrivacyTool({ lang, busy, onStartBusy, onEndBusy, onToast }: Props) {
  const [items, setItems] = useState<CleanableItem[] | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [confirmOpen, setConfirmOpen] = useState(false);

  const selectedList = useMemo(
    () => (items ?? []).filter((i) => selected.has(i.id)),
    [items, selected]
  );
  const selectedBytes = useMemo(
    () => selectedList.reduce((a, b) => a + Math.max(0, b.size), 0),
    [selectedList]
  );

  async function scan() {
    if (busy) return;
    setItems(null);
    setSelected(new Set());
    onStartBusy(tr(lang, "common.analyzing"));
    try {
      const report = await api.privacyScan();
      setItems(report.items);
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      onEndBusy();
    }
  }

  async function clean(createBackup: boolean) {
    setConfirmOpen(false);
    if (busy || selectedList.length === 0) return;
    onStartBusy(tr(lang, "common.cleaning"));
    try {
      const res = await api.privacyClean(selectedList, createBackup);
      const freed = res.reduce((a, r) => a + (r.bytes_recovered ?? 0), 0);
      const count = res.reduce((a, r) => a + (r.items_processed ?? 0), 0);
      onToast(
        tr(lang, "smart.result", { n: count, size: formatBytes(freed, lang) }),
        "success"
      );
      setItems((prev) => (prev ? prev.filter((i) => !selected.has(i.id)) : null));
      setSelected(new Set());
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      onEndBusy();
    }
  }

  return (
    <div className="oc-card overflow-hidden">
      <div
        className="px-4 py-3.5 border-b flex flex-wrap items-center justify-between gap-4"
        style={{ borderColor: "var(--oc-border)" }}
      >
        <div className="space-y-0.5">
          <div className="font-medium text-xs">{tr(lang, "privacy.subtitle")}</div>
          <div className="text-[11px]" style={{ color: "var(--oc-warn)" }}>
            {tr(lang, "privacy.manual")}
          </div>
        </div>
        <button
          type="button"
          disabled={busy}
          onClick={() => void scan()}
          className="oc-btn-primary h-8 px-3.5 text-xs flex items-center gap-1.5 cursor-pointer"
        >
          {busy ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin" />
          ) : (
            <Shield className="w-3.5 h-3.5" />
          )}
          {tr(lang, "privacy.scan")}
        </button>
      </div>

      {!items ? (
        <div className="py-12 text-center text-xs" style={{ color: "var(--oc-text-muted)" }}>
          {tr(lang, "privacy.ready")}
        </div>
      ) : items.length === 0 ? (
        <div className="py-12 text-center text-xs" style={{ color: "var(--oc-ok)" }}>
          {tr(lang, "privacy.empty")}
        </div>
      ) : (
        <>
          <div
            className="divide-y max-h-[460px] overflow-y-auto"
            style={{ borderColor: "var(--oc-border)" }}
          >
            {items.map((item) => (
              <div
                key={item.id}
                className="px-4 py-2.5 flex items-center justify-between gap-3 text-xs oc-row-hover"
                style={{ borderColor: "var(--oc-border)" }}
              >
                <label className="flex items-center gap-2.5 min-w-0 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={selected.has(item.id)}
                    onChange={() =>
                      setSelected((prev) => {
                        const next = new Set(prev);
                        if (next.has(item.id)) next.delete(item.id);
                        else next.add(item.id);
                        return next;
                      })
                    }
                    className="accent-[var(--oc-accent)]"
                  />
                  <div className="min-w-0">
                    <div className="font-mono text-[11.5px] truncate">{item.path}</div>
                    <div className="text-[11px] truncate" style={{ color: "var(--oc-text-muted)" }}>
                      {item.description}
                    </div>
                  </div>
                </label>
                <div className="flex items-center gap-2.5 shrink-0">
                  <span className="font-mono tabular-nums font-medium">
                    {formatBytes(item.size, lang)}
                  </span>
                  <button
                    type="button"
                    onClick={() =>
                      api.revealInExplorer(item.path).catch((e) => onToast(String(e), "error"))
                    }
                    className="p-1 rounded-[6px] oc-row-hover cursor-pointer"
                    style={{ color: "var(--oc-text-muted)" }}
                  >
                    <FolderOpen className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>
            ))}
          </div>
          <div
            className="px-4 py-3 border-t flex justify-end"
            style={{ borderColor: "var(--oc-border)" }}
          >
            <button
              type="button"
              disabled={busy || selectedList.length === 0}
              onClick={() => setConfirmOpen(true)}
              className="oc-btn-primary h-8 px-4 text-xs cursor-pointer tabular-nums"
            >
              {tr(lang, "privacy.clean")} ({selectedList.length})
            </button>
          </div>
        </>
      )}

      <ConfirmCleanModal
        open={confirmOpen}
        lang={lang}
        itemCount={selectedList.length}
        totalBytes={selectedBytes}
        onConfirm={(backup) => void clean(backup)}
        onCancel={() => setConfirmOpen(false)}
      />
    </div>
  );
}
