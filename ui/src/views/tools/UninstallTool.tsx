import { useEffect, useMemo, useState } from "react";
import { Search, Trash2, AlertTriangle, RefreshCw } from "lucide-react";
import type { InstalledProgram, Language } from "../../types/api";
import { tr } from "../../lib/i18n";
import { formatBytes } from "../../lib/format";
import { api } from "../../lib/tauri";
import { AppIcon } from "../../components/AppIcon";

interface Props {
  lang: Language;
  onToast: (msg: string, kind?: "info" | "success" | "error") => void;
}

export function UninstallTool({ lang, onToast }: Props) {
  const [programs, setPrograms] = useState<InstalledProgram[]>([]);
  const [search, setSearch] = useState("");
  const [sortBy, setSortBy] = useState<"name" | "size">("name");
  const [loading, setLoading] = useState(true);

  const load = () => {
    setLoading(true);
    api
      .installedProgramsList()
      .then(setPrograms)
      .catch((e) => onToast(String(e), "error"))
      .finally(() => setLoading(false));
  };

  useEffect(() => {
    load();
  }, []);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    const list = q
      ? programs.filter(
          (p) =>
            p.name.toLowerCase().includes(q) ||
            (p.publisher ?? "").toLowerCase().includes(q)
        )
      : [...programs];
    if (sortBy === "size") {
      list.sort((a, b) => (b.estimated_size_bytes ?? 0) - (a.estimated_size_bytes ?? 0));
    } else {
      list.sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
    }
    return list;
  }, [programs, search, sortBy]);

  async function launch(program: InstalledProgram) {
    try {
      await api.uninstallProgram(program);
      onToast(tr(lang, "uninstall.launched", { name: program.name }), "success");
    } catch (err) {
      onToast(String(err), "error");
    }
  }

  return (
    <div className="space-y-3">
      <div
        className="rounded-lg border px-3.5 py-2.5 flex items-center gap-2.5 text-xs"
        style={{
          backgroundColor: "var(--oc-warn-bg)",
          borderColor: "var(--oc-warn)",
          color: "var(--oc-warn)",
        }}
      >
        <AlertTriangle className="w-4 h-4 shrink-0" />
        <span>{tr(lang, "uninstall.warning")}</span>
      </div>

      <div className="oc-card overflow-hidden">
        <div
          className="px-4 py-3 border-b flex flex-wrap items-center justify-between gap-3"
          style={{ borderColor: "var(--oc-border)" }}
        >
          <div className="relative flex-1 min-w-[220px] max-w-md">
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
            <select
              value={sortBy}
              onChange={(e) => setSortBy(e.target.value as "name" | "size")}
              className="h-8 px-2.5 rounded-[7px] text-xs border outline-none cursor-pointer"
              style={{
                backgroundColor: "var(--oc-input)",
                borderColor: "var(--oc-border)",
                color: "var(--oc-text)",
              }}
            >
              <option value="name">{tr(lang, "uninstall.sort_name")}</option>
              <option value="size">{tr(lang, "uninstall.sort_size")}</option>
            </select>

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

        {filtered.length === 0 ? (
          <div className="py-12 text-center text-xs" style={{ color: "var(--oc-text-muted)" }}>
            {loading ? tr(lang, "common.loading") : tr(lang, "uninstall.empty")}
          </div>
        ) : (
          <div
            className="divide-y max-h-[500px] overflow-y-auto"
            style={{ borderColor: "var(--oc-border)" }}
          >
            {filtered.map((p, idx) => (
              <div
                key={`${p.name}-${idx}`}
                className="px-4 py-2.5 flex items-center justify-between gap-3 text-xs oc-row-hover"
                style={{ borderColor: "var(--oc-border)" }}
              >
                <div className="flex items-center gap-3 min-w-0">
                  <AppIcon name={p.name} src={p.icon_data_url} size={32} />
                  <div className="min-w-0">
                    <div className="font-medium text-[13px] truncate">{p.name}</div>
                    <div className="text-[11px] truncate" style={{ color: "var(--oc-text-muted)" }}>
                      {p.publisher ?? "—"}
                      {p.version ? ` · v${p.version}` : ""}
                    </div>
                  </div>
                </div>

                <div className="flex items-center gap-4 shrink-0">
                  <div className="text-right">
                    <div className="font-semibold font-mono tabular-nums">
                      {p.estimated_size_bytes ? formatBytes(p.estimated_size_bytes, lang) : "—"}
                    </div>
                    <div className="text-[10.5px]" style={{ color: "var(--oc-text-subtle)" }}>
                      {p.machine_wide ? tr(lang, "uninstall.computer") : tr(lang, "uninstall.user")}
                    </div>
                  </div>
                  <button
                    type="button"
                    disabled={!p.uninstall_string}
                    onClick={() => void launch(p)}
                    className="oc-btn-secondary h-7 px-2.5 text-xs flex items-center gap-1.5 cursor-pointer"
                  >
                    <Trash2 className="w-3 h-3" />
                    {p.uninstall_string
                      ? tr(lang, "uninstall.launch")
                      : tr(lang, "uninstall.no_command")}
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}

        <div
          className="px-4 py-2 border-t flex items-center justify-between text-[11px] font-mono tabular-nums"
          style={{ borderColor: "var(--oc-border)", color: "var(--oc-text-subtle)" }}
        >
          <span>{tr(lang, "uninstall.count", { n: filtered.length })}</span>
          <span>{tr(lang, "uninstall.programs")}</span>
        </div>
      </div>
    </div>
  );
}
