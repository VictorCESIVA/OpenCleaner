import { useEffect, useMemo, useState } from "react";
import {
  RotateCcw,
  Trash2,
  KeyRound,
  Search,
  RefreshCw,
  ShieldCheck,
  AlertTriangle,
  X,
} from "lucide-react";
import type { BackupInventoryDto, Language } from "../types/api";
import { tr } from "../lib/i18n";
import { formatBytes, formatDateTime } from "../lib/format";
import { api } from "../lib/tauri";
import { ConfirmActionModal } from "../components/ConfirmActionModal";

interface RestoreViewProps {
  lang: Language;
  busy: boolean;
  onStartBusy: (label: string) => void;
  onEndBusy: () => void;
  onToast: (msg: string, kind?: "info" | "success" | "error") => void;
}

export function RestoreView({
  lang,
  busy,
  onStartBusy,
  onEndBusy,
  onToast,
}: RestoreViewProps) {
  const [inventory, setInventory] = useState<BackupInventoryDto | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [search, setSearch] = useState("");
  const [loading, setLoading] = useState(true);
  const [confirmMode, setConfirmMode] = useState<"restore" | "delete" | null>(null);

  const [recoveryOpen, setRecoveryOpen] = useState(false);
  const [recoveryCode, setRecoveryCode] = useState<string | null>(null);
  const [recoverInput, setRecoverInput] = useState("");

  const load = () => {
    setLoading(true);
    api
      .backupInventory()
      .then((inv) => {
        setInventory(inv);
        setSelected(new Set());
      })
      .catch((e) => onToast(String(e), "error"))
      .finally(() => setLoading(false));
  };

  useEffect(() => {
    load();
  }, []);

  const filtered = useMemo(() => {
    if (!inventory) return [];
    const q = search.trim().toLowerCase();
    if (!q) return inventory.backups;
    return inventory.backups.filter((b) => b.original_path.toLowerCase().includes(q));
  }, [inventory, search]);

  async function runRestore() {
    setConfirmMode(null);
    const ids = Array.from(selected);
    if (busy || ids.length === 0) return;
    onStartBusy(tr(lang, "common.restore"));
    try {
      const res = await api.backupRestore(ids);
      onToast(
        tr(lang, "restore.result", { ok: res.succeeded, failed: res.failed }),
        res.failed > 0 ? "info" : "success"
      );
      load();
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      onEndBusy();
    }
  }

  async function runDelete() {
    setConfirmMode(null);
    const ids = Array.from(selected);
    if (busy || ids.length === 0) return;
    onStartBusy(tr(lang, "common.delete"));
    try {
      const res = await api.backupDelete(ids);
      onToast(
        tr(lang, "restore.deleted", { ok: res.succeeded, failed: res.failed }),
        res.failed > 0 ? "info" : "success"
      );
      load();
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      onEndBusy();
    }
  }

  async function openRecovery(regenerate = false) {
    setRecoveryOpen(true);
    try {
      const code = await api.backupGetRecoveryCode(regenerate);
      setRecoveryCode(code);
    } catch (err) {
      onToast(String(err), "error");
    }
  }

  async function submitRecoverKey() {
    if (!recoverInput.trim()) return;
    try {
      const ok = await api.backupRecoverKey(recoverInput.trim());
      if (ok) {
        onToast(tr(lang, "restore.key_ok"), "success");
        setRecoverInput("");
        setRecoveryOpen(false);
        load();
      } else {
        onToast(tr(lang, "common.error"), "error");
      }
    } catch (err) {
      onToast(String(err), "error");
    }
  }

  return (
    <div className="space-y-4 oc-animate-in">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-[19px] font-semibold tracking-[-0.015em]">
            {tr(lang, "restore.title")}
          </h1>
          <p className="text-xs mt-0.5" style={{ color: "var(--oc-text-muted)" }}>
            {tr(lang, "restore.subtitle")}
          </p>
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => void openRecovery(false)}
            className="oc-btn-secondary h-8 px-3 text-xs flex items-center gap-1.5 cursor-pointer"
          >
            <KeyRound className="w-3.5 h-3.5" />
            {tr(lang, "restore.recovery")}
          </button>
          <button
            type="button"
            onClick={load}
            className="oc-btn-secondary h-8 px-3 text-xs flex items-center gap-1.5 cursor-pointer"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${loading ? "animate-spin" : ""}`} />
            {tr(lang, "common.refresh")}
          </button>
        </div>
      </div>

      {/* Key & Issues Status */}
      {inventory && (
        <div className="flex flex-wrap items-center gap-2 text-xs">
          <span
            className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-[5px] font-medium"
            style={{
              backgroundColor: inventory.key_available ? "var(--oc-ok-bg)" : "var(--oc-danger-bg)",
              color: inventory.key_available ? "var(--oc-ok)" : "var(--oc-danger)",
            }}
          >
            <ShieldCheck className="w-3.5 h-3.5" />
            {inventory.key_available ? tr(lang, "restore.key_ok") : tr(lang, "restore.key_missing")}
          </span>
          <span
            className="px-2.5 py-1 rounded-[5px] border"
            style={{
              backgroundColor: "var(--oc-card)",
              borderColor: "var(--oc-border)",
              color: "var(--oc-text-muted)",
            }}
          >
            {inventory.has_recovery_code
              ? tr(lang, "restore.recovery_ok")
              : tr(lang, "restore.recovery_missing")}
          </span>
          {inventory.issues.length > 0 && (
            <span
              className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-[5px]"
              style={{ backgroundColor: "var(--oc-warn-bg)", color: "var(--oc-warn)" }}
            >
              <AlertTriangle className="w-3.5 h-3.5" />
              {tr(lang, "restore.issues", { n: inventory.issues.length })}
            </span>
          )}
        </div>
      )}

      {/* Unified Inventory Card */}
      <div className="oc-card overflow-hidden">
        <div
          className="px-4 py-3 border-b flex flex-wrap items-center justify-between gap-3"
          style={{ borderColor: "var(--oc-border)" }}
        >
          <div className="relative flex-1 max-w-sm">
            <Search
              className="w-3.5 h-3.5 absolute left-2.5 top-1/2 -translate-y-1/2"
              style={{ color: "var(--oc-text-subtle)" }}
            />
            <input
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={tr(lang, "common.search")}
              className="w-full h-8 pl-8 pr-3 rounded-[7px] text-xs border outline-none"
              style={{
                backgroundColor: "var(--oc-input)",
                borderColor: "var(--oc-border)",
                color: "var(--oc-text)",
              }}
            />
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={!filtered.length}
              onClick={() => setSelected(new Set(filtered.map((b) => b.backup_id)))}
              className="oc-btn-secondary h-8 px-3 text-xs cursor-pointer"
            >
              {tr(lang, "common.select_all")}
            </button>
            <button
              type="button"
              disabled={!selected.size}
              onClick={() => setSelected(new Set())}
              className="oc-btn-secondary h-8 px-3 text-xs cursor-pointer"
            >
              {tr(lang, "common.clear")}
            </button>
          </div>
        </div>

        {!inventory || inventory.backups.length === 0 ? (
          <div className="py-12 text-center text-xs" style={{ color: "var(--oc-text-muted)" }}>
            {loading ? tr(lang, "common.loading") : tr(lang, "restore.empty")}
          </div>
        ) : filtered.length === 0 ? (
          <div className="py-12 text-center text-xs" style={{ color: "var(--oc-text-muted)" }}>
            {tr(lang, "restore.no_match")}
          </div>
        ) : (
          <div
            className="divide-y max-h-[420px] overflow-y-auto"
            style={{ borderColor: "var(--oc-border)" }}
          >
            {filtered.map((b) => (
              <label
                key={b.backup_id}
                className="px-4 py-2.5 flex items-center justify-between gap-3 text-xs cursor-pointer oc-row-hover"
                style={{ borderColor: "var(--oc-border)" }}
              >
                <div className="flex items-center gap-2.5 min-w-0">
                  <input
                    type="checkbox"
                    checked={selected.has(b.backup_id)}
                    onChange={() =>
                      setSelected((prev) => {
                        const next = new Set(prev);
                        if (next.has(b.backup_id)) next.delete(b.backup_id);
                        else next.add(b.backup_id);
                        return next;
                      })
                    }
                    className="accent-[var(--oc-accent)]"
                  />
                  <div className="min-w-0">
                    <div className="font-mono text-[11.5px] truncate">{b.original_path}</div>
                    <div className="text-[11px]" style={{ color: "var(--oc-text-subtle)" }}>
                      {formatDateTime(b.created_at, lang)}
                    </div>
                  </div>
                </div>
                <span className="font-mono tabular-nums font-medium shrink-0">
                  {formatBytes(b.size, lang)}
                </span>
              </label>
            ))}
          </div>
        )}

        <div
          className="px-4 py-3 border-t flex items-center justify-end gap-2"
          style={{ borderColor: "var(--oc-border)" }}
        >
          <button
            type="button"
            disabled={busy || selected.size === 0}
            onClick={() => setConfirmMode("delete")}
            className="oc-btn-secondary h-8 px-3 text-xs flex items-center gap-1.5 cursor-pointer"
            style={{ color: "var(--oc-danger)" }}
          >
            <Trash2 className="w-3.5 h-3.5" />
            {tr(lang, "restore.delete_selected")}
          </button>
          <button
            type="button"
            disabled={busy || selected.size === 0}
            onClick={() => setConfirmMode("restore")}
            className="oc-btn-primary h-8 px-3.5 text-xs flex items-center gap-1.5 cursor-pointer"
          >
            <RotateCcw className="w-3.5 h-3.5" />
            {tr(lang, "restore.restore_selected", { n: selected.size })}
          </button>
        </div>
      </div>

      <ConfirmActionModal
        open={confirmMode === "restore"}
        lang={lang}
        title={tr(lang, "restore.confirm_title")}
        message={tr(lang, "restore.confirm_restore", { n: selected.size })}
        warning={tr(lang, "restore.collision_warning")}
        confirmLabel={tr(lang, "common.restore")}
        onConfirm={() => void runRestore()}
        onCancel={() => setConfirmMode(null)}
      />

      <ConfirmActionModal
        open={confirmMode === "delete"}
        lang={lang}
        title={tr(lang, "restore.confirm_title")}
        message={tr(lang, "restore.confirm_delete", { n: selected.size })}
        confirmLabel={tr(lang, "common.delete")}
        danger
        onConfirm={() => void runDelete()}
        onCancel={() => setConfirmMode(null)}
      />

      {recoveryOpen && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-[2px] p-4">
          <div className="oc-card w-full max-w-md p-5 oc-animate-in space-y-4">
            <div className="flex items-center justify-between">
              <h2 className="text-[15px] font-semibold">{tr(lang, "restore.recovery")}</h2>
              <button
                type="button"
                onClick={() => setRecoveryOpen(false)}
                className="p-1 rounded-[6px] oc-row-hover cursor-pointer"
                style={{ color: "var(--oc-text-muted)" }}
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <p className="text-xs" style={{ color: "var(--oc-text-muted)" }}>
              {tr(lang, "restore.code_hint")}
            </p>

            {recoveryCode && (
              <div
                className="p-3 rounded-lg font-mono text-sm text-center tracking-wider select-all border"
                style={{ backgroundColor: "var(--oc-input)", borderColor: "var(--oc-border-strong)" }}
              >
                {recoveryCode}
              </div>
            )}

            <div className="flex justify-end">
              <button
                type="button"
                onClick={() => void openRecovery(true)}
                className="oc-btn-secondary h-8 px-3 text-xs cursor-pointer"
              >
                {tr(lang, "restore.regenerate")}
              </button>
            </div>

            {!inventory?.key_available && (
              <div className="pt-3 border-t space-y-2" style={{ borderColor: "var(--oc-border)" }}>
                <div className="text-xs font-semibold">{tr(lang, "restore.recover")}</div>
                <div className="flex gap-2">
                  <input
                    value={recoverInput}
                    onChange={(e) => setRecoverInput(e.target.value)}
                    placeholder="XXXX-XXXX-..."
                    className="flex-1 h-8 px-3 rounded-[7px] text-xs font-mono border outline-none"
                    style={{ backgroundColor: "var(--oc-input)", borderColor: "var(--oc-border)" }}
                  />
                  <button
                    type="button"
                    onClick={() => void submitRecoverKey()}
                    className="oc-btn-primary h-8 px-3.5 text-xs cursor-pointer"
                  >
                    {tr(lang, "restore.recover")}
                  </button>
                </div>
              </div>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
