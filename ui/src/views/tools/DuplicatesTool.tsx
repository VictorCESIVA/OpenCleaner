import { useMemo, useState } from "react";
import { Copy, FolderOpen, Loader2, ShieldCheck } from "lucide-react";
import type { CleanableItem, Language } from "../../types/api";
import { tr } from "../../lib/i18n";
import { formatBytes } from "../../lib/format";
import { api, pickFolder } from "../../lib/tauri";
import { ConfirmCleanModal } from "../../components/ConfirmCleanModal";

interface Props {
  lang: Language;
  busy: boolean;
  onStartBusy: (label: string) => void;
  onEndBusy: () => void;
  onToast: (msg: string, kind?: "info" | "success" | "error") => void;
}

export function DuplicatesTool({ lang, busy, onStartBusy, onEndBusy, onToast }: Props) {
  const [root, setRoot] = useState("C:\\Users");
  const [items, setItems] = useState<CleanableItem[] | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [confirmOpen, setConfirmOpen] = useState(false);

  const groups = useMemo(() => {
    if (!items) return [];
    const map = new Map<string, { keeper: string; copies: CleanableItem[] }>();
    for (const item of items) {
      const gid = item.duplicate_group_id ?? item.original_path ?? item.id;
      const existing = map.get(gid) ?? {
        keeper: item.original_path ?? "",
        copies: [],
      };
      existing.copies.push(item);
      map.set(gid, existing);
    }
    return Array.from(map.entries());
  }, [items]);

  const selectedItems = useMemo(
    () => (items ?? []).filter((i) => selected.has(i.id)),
    [items, selected]
  );
  const selectedBytes = useMemo(
    () => selectedItems.reduce((a, b) => a + Math.max(0, b.size), 0),
    [selectedItems]
  );

  async function scan() {
    if (busy || !root.trim()) return;
    setItems(null);
    setSelected(new Set());
    onStartBusy(tr(lang, "dup.scanning"));
    try {
      const found = await api.duplicatesScan(root.trim());
      setItems(found);
      setSelected(new Set(found.map((i) => i.id)));
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      onEndBusy();
    }
  }

  async function clean(createBackup: boolean) {
    setConfirmOpen(false);
    if (busy || selectedItems.length === 0) return;
    onStartBusy(tr(lang, "common.cleaning"));
    try {
      const res = await api.duplicatesClean(selectedItems, createBackup);
      const msg = tr(lang, "dup.result", {
        files: res.items_processed ?? 0,
        bytes: formatBytes(res.bytes_recovered ?? 0, lang),
      });
      onToast(res.success ? msg : res.message, res.success ? "success" : "error");
      if (res.success) {
        setItems((prev) => (prev ? prev.filter((i) => !selected.has(i.id)) : null));
        setSelected(new Set());
      }
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      onEndBusy();
    }
  }

  return (
    <div className="space-y-4">
      <div className="oc-card p-4 space-y-3">
        <div className="text-xs font-medium" style={{ color: "var(--oc-text-muted)" }}>
          {tr(lang, "dup.root")}
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <input
            value={root}
            onChange={(e) => setRoot(e.target.value)}
            className="flex-1 min-w-[220px] h-8 px-3 rounded-[7px] text-xs font-mono border outline-none"
            style={{
              backgroundColor: "var(--oc-input)",
              borderColor: "var(--oc-border)",
              color: "var(--oc-text)",
            }}
          />
          <button
            type="button"
            onClick={() =>
              pickFolder(tr(lang, "dup.root")).then((dir) => dir && setRoot(dir)).catch(() => {})
            }
            className="oc-btn-secondary h-8 px-3 text-xs flex items-center gap-1.5 cursor-pointer"
          >
            <FolderOpen className="w-3.5 h-3.5" />
            {tr(lang, "common.browse")}
          </button>
          <button
            type="button"
            disabled={busy || !root.trim()}
            onClick={() => void scan()}
            className="oc-btn-primary h-8 px-3.5 text-xs flex items-center gap-1.5 cursor-pointer"
          >
            {busy ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Copy className="w-3.5 h-3.5" />
            )}
            {tr(lang, "dup.scan")}
          </button>
        </div>
        <div className="flex items-center gap-2 text-xs" style={{ color: "var(--oc-text-muted)" }}>
          <ShieldCheck className="w-3.5 h-3.5 shrink-0" style={{ color: "var(--oc-accent)" }} />
          <span>{tr(lang, "dup.verify")}</span>
        </div>
      </div>

      <div className="oc-card overflow-hidden">
        {!items ? (
          <div className="py-12 text-center text-xs" style={{ color: "var(--oc-text-muted)" }}>
            {tr(lang, "dup.ready")}
          </div>
        ) : groups.length === 0 ? (
          <div className="py-12 text-center text-xs" style={{ color: "var(--oc-text-muted)" }}>
            {tr(lang, "dup.no_groups")}
          </div>
        ) : (
          <>
            <div
              className="px-4 py-3 border-b flex items-center justify-between text-xs"
              style={{ borderColor: "var(--oc-border)" }}
            >
              <span className="font-semibold tabular-nums">
                {tr(lang, "dup.groups")} : {groups.length}
              </span>
              <button
                type="button"
                disabled={busy || selectedItems.length === 0}
                onClick={() => setConfirmOpen(true)}
                className="oc-btn-primary h-8 px-3.5 text-xs cursor-pointer tabular-nums"
              >
                {tr(lang, "dup.delete")} ({selectedItems.length} · {formatBytes(selectedBytes, lang)})
              </button>
            </div>

            <div
              className="divide-y max-h-[460px] overflow-y-auto"
              style={{ borderColor: "var(--oc-border)" }}
            >
              {groups.map(([gid, group]) => (
                <div key={gid} className="px-4 py-3 space-y-2" style={{ borderColor: "var(--oc-border)" }}>
                  {group.keeper && (
                    <div
                      className="flex items-center gap-2 text-xs pb-1.5 border-b"
                      style={{ borderColor: "var(--oc-border)" }}
                    >
                      <span
                        className="px-1.5 py-0.5 rounded-[5px] text-[11px] font-medium shrink-0"
                        style={{ backgroundColor: "var(--oc-ok-bg)", color: "var(--oc-ok)" }}
                      >
                        {tr(lang, "dup.keep")}
                      </span>
                      <span className="font-mono text-[11.5px] truncate">{group.keeper}</span>
                    </div>
                  )}
                  <div className="space-y-1.5">
                    {group.copies.map((copy) => (
                      <label
                        key={copy.id}
                        className="flex items-center justify-between gap-3 text-xs cursor-pointer"
                      >
                        <div className="flex items-center gap-2.5 min-w-0">
                          <input
                            type="checkbox"
                            checked={selected.has(copy.id)}
                            onChange={() =>
                              setSelected((prev) => {
                                const next = new Set(prev);
                                if (next.has(copy.id)) next.delete(copy.id);
                                else next.add(copy.id);
                                return next;
                              })
                            }
                            className="accent-[var(--oc-accent)]"
                          />
                          <span className="font-mono text-[11.5px] truncate">{copy.path}</span>
                        </div>
                        <span
                          className="font-mono tabular-nums shrink-0"
                          style={{ color: "var(--oc-text-muted)" }}
                        >
                          {formatBytes(copy.size, lang)}
                        </span>
                      </label>
                    ))}
                  </div>
                </div>
              ))}
            </div>
          </>
        )}
      </div>

      <ConfirmCleanModal
        open={confirmOpen}
        lang={lang}
        itemCount={selectedItems.length}
        totalBytes={selectedBytes}
        onConfirm={(backup) => void clean(backup)}
        onCancel={() => setConfirmOpen(false)}
      />
    </div>
  );
}
