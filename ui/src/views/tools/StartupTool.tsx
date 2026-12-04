import { useEffect, useMemo, useState } from "react";
import { RefreshCw, Power, Search } from "lucide-react";
import type { Language, StartupEntry, StartupListDto } from "../../types/api";
import { tr } from "../../lib/i18n";
import { api } from "../../lib/tauri";
import { AppIcon } from "../../components/AppIcon";

interface Props {
  lang: Language;
  onToast: (msg: string, kind?: "info" | "success" | "error") => void;
}

export function StartupTool({ lang, onToast }: Props) {
  const [data, setData] = useState<StartupListDto | null>(null);
  const [loading, setLoading] = useState(true);
  const [search, setSearch] = useState("");
  const [sortBy, setSortBy] = useState<"name" | "impact">("name");

  const load = () => {
    setLoading(true);
    api
      .startupList()
      .then(setData)
      .catch((e) => onToast(String(e), "error"))
      .finally(() => setLoading(false));
  };

  useEffect(() => {
    load();
  }, []);

  async function toggle(entry: StartupEntry, enable: boolean) {
    try {
      await api.startupSetEnabled(entry, enable);
      onToast(
        `${entry.name} · ${enable ? tr(lang, "startup.enable") : tr(lang, "startup.disable")}`,
        "success"
      );
      load();
    } catch (err) {
      onToast(String(err), "error");
    }
  }

  const combined = useMemo(() => {
    if (!data) return [];
    const q = search.trim().toLowerCase();
    const list = [
      ...data.enabled.map((entry) => ({ entry, isEnabled: true })),
      ...data.disabled.map((entry) => ({ entry, isEnabled: false })),
    ].filter(
      ({ entry }) =>
        !q ||
        entry.name.toLowerCase().includes(q) ||
        entry.command.toLowerCase().includes(q)
    );
    const weight = (imp: string) => (imp === "high" ? 3 : imp === "medium" ? 2 : 1);
    if (sortBy === "impact") {
      list.sort((a, b) => weight(b.entry.impact) - weight(a.entry.impact));
    } else {
      list.sort((a, b) => a.entry.name.toLowerCase().localeCompare(b.entry.name.toLowerCase()));
    }
    return list;
  }, [data, search, sortBy]);

  function ImpactText({ impact }: { impact: string }) {
    const key = impact === "high" ? "startup.high" : impact === "low" ? "startup.low" : "startup.medium";
    const color =
      impact === "high"
        ? "var(--oc-danger)"
        : impact === "low"
          ? "var(--oc-ok)"
          : "var(--oc-warn)";
    return (
      <span className="text-[11px] font-medium" style={{ color }}>
        {tr(lang, "startup.impact_label", { level: tr(lang, key).toLowerCase() })}
      </span>
    );
  }

  return (
    <div className="oc-card overflow-hidden">
      {/* Toolbar Header */}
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
            onChange={(e) => setSortBy(e.target.value as "name" | "impact")}
            className="h-8 px-2.5 rounded-[7px] text-xs border outline-none cursor-pointer"
            style={{
              backgroundColor: "var(--oc-input)",
              borderColor: "var(--oc-border)",
              color: "var(--oc-text)",
            }}
          >
            <option value="name">{tr(lang, "startup.sort_name")}</option>
            <option value="impact">{tr(lang, "startup.sort_impact")}</option>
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

      {/* Hairline-divided Startup Rows */}
      {combined.length === 0 ? (
        <div className="text-xs py-12 text-center" style={{ color: "var(--oc-text-muted)" }}>
          {loading ? tr(lang, "common.loading") : tr(lang, "startup.empty")}
        </div>
      ) : (
        <div
          className="divide-y max-h-[540px] overflow-y-auto"
          style={{ borderColor: "var(--oc-border)" }}
        >
          {combined.map(({ entry, isEnabled }) => (
            <div
              key={`${entry.registry_key}-${entry.name}`}
              className="px-4 py-3 flex items-center justify-between gap-4 oc-row-hover"
              style={{ borderColor: "var(--oc-border)" }}
            >
              <div className="flex items-center gap-3 min-w-0">
                <AppIcon name={entry.name} src={entry.icon_data_url} size={32} />
                <div className="min-w-0 space-y-0.5">
                  <div className="font-medium text-[13px] truncate">{entry.name}</div>
                  <div
                    className="text-[11px] font-mono truncate"
                    style={{ color: "var(--oc-text-muted)" }}
                  >
                    {entry.command}
                  </div>
                  <ImpactText impact={entry.impact} />
                </div>
              </div>

              <div className="flex items-center gap-3 shrink-0">
                <div className="text-right space-y-0.5">
                  <div>
                    <span
                      className="px-2 py-0.5 rounded-[5px] text-[11px] font-medium"
                      style={{
                        backgroundColor: isEnabled ? "var(--oc-ok-bg)" : "var(--oc-input)",
                        color: isEnabled ? "var(--oc-ok)" : "var(--oc-text-muted)",
                      }}
                    >
                      {isEnabled
                        ? tr(lang, "startup.active_pill")
                        : tr(lang, "startup.disabled_pill")}
                    </span>
                  </div>
                  <div
                    className="text-[10.5px] font-mono"
                    style={{ color: "var(--oc-text-subtle)" }}
                  >
                    {entry.hive} · {entry.location.split("\\").pop()}
                  </div>
                </div>

                <button
                  type="button"
                  disabled={entry.hive !== "HKCU"}
                  onClick={() => void toggle(entry, !isEnabled)}
                  className="oc-btn-secondary h-7 px-2.5 text-xs flex items-center gap-1.5 shrink-0 cursor-pointer"
                >
                  <Power className="w-3 h-3" />
                  {isEnabled ? tr(lang, "startup.disable") : tr(lang, "startup.enable")}
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
