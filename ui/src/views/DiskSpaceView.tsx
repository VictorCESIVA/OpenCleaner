import { useEffect, useMemo, useRef, useState } from "react";
import {
  HardDrive,
  Folder,
  File,
  ArrowUp,
  FolderOpen,
  ShieldAlert,
  Search,
  Loader2,
} from "lucide-react";
import type {
  DiskScanDto,
  DiskUsageNode,
  Language,
  SystemDriveInfo,
  TreemapTile,
} from "../types/api";
import { tr } from "../lib/i18n";
import { formatBytes } from "../lib/format";
import { api } from "../lib/tauri";
import { AppIcon } from "../components/AppIcon";

interface DiskSpaceViewProps {
  lang: Language;
  busy: boolean;
  onStartBusy: (label: string) => void;
  onEndBusy: () => void;
  onToast: (msg: string, kind?: "info" | "success" | "error") => void;
}

const TILE_COLORS = [
  "#2a5c52",
  "#264f85",
  "#4c4282",
  "#276473",
  "#356840",
  "#43535e",
];

function findNodeByTrail(root: DiskUsageNode, trail: string[]): DiskUsageNode {
  let node = root;
  for (const name of trail) {
    const child = node.children.find((c) => !c.is_file && c.name === name);
    if (!child) break;
    node = child;
  }
  return node;
}

export function DiskSpaceView({
  lang,
  busy,
  onStartBusy,
  onEndBusy,
  onToast,
}: DiskSpaceViewProps) {
  const [drives, setDrives] = useState<SystemDriveInfo[]>([]);
  const [selectedDrive, setSelectedDrive] = useState<string>("C:\\");
  const [scanPath, setScanPath] = useState<string>("C:\\");
  const [scanData, setScanData] = useState<DiskScanDto | null>(null);
  const [trail, setTrail] = useState<string[]>([]);
  const [tab, setTab] = useState<"folders" | "largest" | "apps">("folders");
  const [tiles, setTiles] = useState<TreemapTile[]>([]);
  const [hoveredKey, setHoveredKey] = useState<string | null>(null);
  const mapContainerRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    api
      .listDrivesInfo()
      .then((list) => {
        setDrives(list);
        if (list.length > 0) {
          setSelectedDrive(list[0].drive);
          setScanPath(list[0].drive);
        }
      })
      .catch(() => {});
  }, []);

  const currentNode = useMemo(() => {
    if (!scanData) return null;
    return findNodeByTrail(scanData.result.root, trail);
  }, [scanData, trail]);

  useEffect(() => {
    if (!currentNode || tab !== "folders") {
      setTiles([]);
      return;
    }
    const items = currentNode.children
      .filter((c) => c.size > 0)
      .slice(0, 32)
      .map((c) => ({ key: c.full_path, value: c.size }));
    if (items.length === 0) {
      setTiles([]);
      return;
    }
    const width = mapContainerRef.current?.clientWidth || 760;
    const height = 280;
    api
      .computeTreemap(items, width, height)
      .then(setTiles)
      .catch(() => setTiles([]));
  }, [currentNode, tab]);

  async function runScan(targetPath?: string) {
    if (busy) return;
    const target = targetPath ?? scanPath;
    setScanPath(target);
    onStartBusy(tr(lang, "disk.scanning"));
    try {
      const res = await api.diskScan(target);
      setScanData(res);
      setTrail([]);
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      onEndBusy();
    }
  }

  const nodeMap = useMemo(() => {
    const map = new Map<string, DiskUsageNode>();
    if (currentNode) {
      for (const child of currentNode.children) {
        map.set(child.full_path, child);
      }
    }
    return map;
  }, [currentNode]);

  const hoveredNode = hoveredKey ? nodeMap.get(hoveredKey) : undefined;

  return (
    <div className="space-y-4 oc-animate-in">
      <div>
        <h1 className="text-[19px] font-semibold tracking-[-0.015em]">
          {tr(lang, "disk.title")}
        </h1>
        <p className="text-xs mt-0.5" style={{ color: "var(--oc-text-muted)" }}>
          {tr(lang, "disk.readonly")}
        </p>
      </div>

      {/* Drive Selector + Path Scan Bar */}
      <div className="oc-card p-4 space-y-3">
        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2.5">
          {drives.map((d) => {
            const active = d.drive.toLowerCase() === selectedDrive.toLowerCase();
            const used = Math.max(0, d.total_bytes - d.free_bytes);
            const pct = d.total_bytes > 0 ? Math.round((used / d.total_bytes) * 100) : 0;
            return (
              <button
                key={d.drive}
                type="button"
                disabled={busy}
                onClick={() => {
                  setSelectedDrive(d.drive);
                  setScanPath(d.drive);
                  void runScan(d.drive);
                }}
                className="p-3 rounded-lg border text-left transition-colors cursor-pointer oc-row-hover"
                style={{
                  backgroundColor: active ? "var(--oc-active-row)" : "var(--oc-card-elevated)",
                  borderColor: active ? "var(--oc-border-strong)" : "var(--oc-border)",
                }}
              >
                <div className="flex items-center justify-between mb-2">
                  <div className="flex items-center gap-2">
                    <HardDrive
                      className="w-3.5 h-3.5"
                      style={{ color: active ? "var(--oc-accent)" : "var(--oc-text-muted)" }}
                    />
                    <span className="font-semibold font-mono text-xs">{d.drive}</span>
                  </div>
                  <span
                    className="text-[11px] font-mono tabular-nums font-medium"
                    style={{ color: "var(--oc-text-muted)" }}
                  >
                    {pct}%
                  </span>
                </div>
                <div
                  className="h-1.5 rounded-full overflow-hidden mb-1.5"
                  style={{ backgroundColor: "var(--oc-input)" }}
                >
                  <div
                    className="h-full rounded-full"
                    style={{
                      width: `${pct}%`,
                      backgroundColor: pct > 88 ? "var(--oc-danger)" : "var(--oc-accent)",
                    }}
                  />
                </div>
                <div
                  className="text-[11px] font-mono tabular-nums"
                  style={{ color: "var(--oc-text-subtle)" }}
                >
                  {formatBytes(d.free_bytes, lang)} {tr(lang, "smart.disk_free").toLowerCase()} /{" "}
                  {formatBytes(d.total_bytes, lang)}
                </div>
              </button>
            );
          })}
        </div>

        <div className="flex items-center gap-2">
          <input
            value={scanPath}
            onChange={(e) => setScanPath(e.target.value)}
            className="flex-1 h-8 px-3 rounded-[7px] text-xs font-mono border outline-none"
            style={{
              backgroundColor: "var(--oc-input)",
              borderColor: "var(--oc-border)",
              color: "var(--oc-text)",
            }}
          />
          <button
            type="button"
            disabled={busy || !scanPath.trim()}
            onClick={() => void runScan()}
            className="oc-btn-primary h-8 px-3.5 text-xs flex items-center gap-1.5 cursor-pointer"
          >
            {busy ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Search className="w-3.5 h-3.5" />
            )}
            {tr(lang, "disk.scan")}
          </button>
        </div>
      </div>

      {!scanData || !currentNode ? (
        <div className="oc-card p-12 text-center text-xs" style={{ color: "var(--oc-text-muted)" }}>
          {tr(lang, "disk.empty")}
        </div>
      ) : (
        <div className="oc-card overflow-hidden">
          {/* Totals & Path Navigation */}
          <div
            className="px-4 py-3 border-b flex flex-wrap items-center justify-between gap-3"
            style={{ borderColor: "var(--oc-border)" }}
          >
            <div className="flex items-center gap-2 text-xs min-w-0">
              <button
                type="button"
                disabled={trail.length === 0}
                onClick={() => setTrail((t) => t.slice(0, -1))}
                className="oc-btn-secondary h-7 px-2.5 text-xs flex items-center gap-1 cursor-pointer"
              >
                <ArrowUp className="w-3.5 h-3.5" />
                {tr(lang, "disk.up")}
              </button>
              <span className="font-mono truncate font-medium">{currentNode.full_path}</span>
            </div>

            <div className="text-[11px] font-mono tabular-nums" style={{ color: "var(--oc-text-muted)" }}>
              {tr(lang, "disk.totals", {
                size: formatBytes(scanData.result.total_size, lang),
                files: scanData.result.total_files,
                dirs: scanData.result.total_directories,
                skipped: scanData.result.skipped_entries,
              })}
            </div>
          </div>

          {/* Sub-tabs */}
          <div
            className="px-4 py-2 border-b flex items-center gap-1.5"
            style={{ borderColor: "var(--oc-border)", backgroundColor: "var(--oc-card-elevated)" }}
          >
            {(
              [
                ["folders", "disk.tab.folders"],
                ["largest", "disk.largest"],
                ["apps", "disk.tab.applications"],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                onClick={() => setTab(id)}
                className="px-3 py-1 rounded-[6px] text-xs font-medium cursor-pointer border"
                style={{
                  backgroundColor: tab === id ? "var(--oc-active-row)" : "transparent",
                  color: tab === id ? "var(--oc-text)" : "var(--oc-text-muted)",
                  borderColor: tab === id ? "var(--oc-border-strong)" : "transparent",
                }}
              >
                {tr(lang, label)}
              </button>
            ))}
          </div>

          {tab === "folders" && (
            <div className="p-4 space-y-4">
              {/* Interactive Squarified Treemap */}
              <div className="space-y-1.5">
                <div
                  ref={mapContainerRef}
                  className="relative w-full h-[270px] rounded-lg overflow-hidden border"
                  style={{ backgroundColor: "var(--oc-input)", borderColor: "var(--oc-border)" }}
                >
                  {tiles.map((tile, idx) => {
                    const node = nodeMap.get(tile.key);
                    if (!node) return null;
                    const isProtected = node.is_protected;
                    const bg = isProtected
                      ? "rgba(186, 128, 56, 0.42)"
                      : TILE_COLORS[idx % TILE_COLORS.length];
                    const showLabel = tile.width > 74 && tile.height > 36;
                    return (
                      <button
                        key={tile.key}
                        type="button"
                        onMouseEnter={() => setHoveredKey(tile.key)}
                        onMouseLeave={() => setHoveredKey(null)}
                        onClick={() => {
                          if (!node.is_file) {
                            setTrail((t) => [...t, node.name]);
                          }
                        }}
                        className={`absolute rounded-[5px] text-left p-2 transition-[filter] hover:brightness-110 overflow-hidden ${
                          !node.is_file ? "cursor-pointer" : "cursor-default"
                        }`}
                        style={{
                          left: tile.x,
                          top: tile.y,
                          width: Math.max(0, tile.width),
                          height: Math.max(0, tile.height),
                          backgroundColor: bg,
                          border: isProtected
                            ? "1px solid rgba(243, 186, 128, 0.7)"
                            : "1px solid rgba(255,255,255,0.12)",
                          color: "#f4faf9",
                        }}
                      >
                        {showLabel && (
                          <div className="leading-tight">
                            <div className="text-xs font-medium truncate">{node.name}</div>
                            <div className="text-[11px] opacity-85 font-mono tabular-nums">
                              {formatBytes(node.size, lang)}
                            </div>
                          </div>
                        )}
                      </button>
                    );
                  })}
                </div>
                <div
                  className="h-5 flex items-center justify-between text-xs font-mono"
                  style={{ color: "var(--oc-text-muted)" }}
                >
                  <span>
                    {hoveredNode
                      ? `${hoveredNode.name} · ${formatBytes(hoveredNode.size, lang)}${
                          hoveredNode.is_protected ? ` · ${tr(lang, "disk.protected")}` : ""
                        }`
                      : tr(lang, "disk.treemap")}
                  </span>
                </div>
              </div>

              {/* Children Table */}
              <div
                className="border rounded-lg overflow-hidden divide-y max-h-72 overflow-y-auto"
                style={{ borderColor: "var(--oc-border)" }}
              >
                {currentNode.children.slice(0, 150).map((child) => {
                  const pct =
                    currentNode.size > 0
                      ? Math.min(100, Math.round((child.size / currentNode.size) * 100))
                      : 0;
                  return (
                    <div
                      key={child.full_path}
                      onDoubleClick={() => {
                        if (!child.is_file) setTrail((t) => [...t, child.name]);
                      }}
                      className="px-3.5 py-2 flex items-center justify-between gap-3 text-xs oc-row-hover"
                      style={{ borderColor: "var(--oc-border)" }}
                    >
                      <button
                        type="button"
                        disabled={child.is_file}
                        onClick={() => {
                          if (!child.is_file) setTrail((t) => [...t, child.name]);
                        }}
                        className={`flex items-center gap-2 min-w-0 text-left ${
                          child.is_file ? "cursor-default" : "cursor-pointer hover:underline"
                        }`}
                      >
                        {child.is_file ? (
                          <File className="w-3.5 h-3.5 shrink-0" style={{ color: "var(--oc-text-muted)" }} />
                        ) : (
                          <Folder className="w-3.5 h-3.5 shrink-0" style={{ color: "var(--oc-accent)" }} />
                        )}
                        <span className="truncate font-medium">{child.name}</span>
                        {child.is_protected && (
                          <ShieldAlert className="w-3.5 h-3.5 shrink-0" style={{ color: "var(--oc-warn)" }} />
                        )}
                      </button>

                      <div className="flex items-center gap-3 shrink-0">
                        <div
                          className="w-24 h-1.5 rounded-full overflow-hidden hidden sm:block"
                          style={{ backgroundColor: "var(--oc-input)" }}
                        >
                          <div
                            className="h-full rounded-full"
                            style={{
                              width: `${pct}%`,
                              backgroundColor: child.is_protected ? "var(--oc-warn)" : "var(--oc-accent)",
                            }}
                          />
                        </div>
                        <span className="w-20 text-right font-mono font-semibold tabular-nums">
                          {formatBytes(child.size, lang)}
                        </span>
                        <button
                          type="button"
                          title={tr(lang, "disk.reveal")}
                          onClick={() =>
                            api.revealInExplorer(child.full_path).catch((e) => onToast(String(e), "error"))
                          }
                          className="p-1 rounded-[6px] oc-row-hover cursor-pointer"
                          style={{ color: "var(--oc-text-muted)" }}
                        >
                          <FolderOpen className="w-3.5 h-3.5" />
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          )}

          {tab === "largest" && (
            <div
              className="divide-y max-h-[460px] overflow-y-auto"
              style={{ borderColor: "var(--oc-border)" }}
            >
              {scanData.result.largest_files.map((f) => (
                <div
                  key={f.full_path}
                  className="px-4 py-2.5 flex items-center justify-between gap-3 text-xs oc-row-hover"
                  style={{ borderColor: "var(--oc-border)" }}
                >
                  <div className="min-w-0">
                    <div className="font-medium truncate">{f.name}</div>
                    <div
                      className="font-mono text-[11px] truncate"
                      style={{ color: "var(--oc-text-subtle)" }}
                    >
                      {f.full_path}
                    </div>
                  </div>
                  <div className="flex items-center gap-3 shrink-0">
                    <span className="font-semibold font-mono tabular-nums">
                      {formatBytes(f.size, lang)}
                    </span>
                    <button
                      type="button"
                      onClick={() =>
                        api.revealInExplorer(f.full_path).catch((e) => onToast(String(e), "error"))
                      }
                      className="oc-btn-secondary h-7 px-2.5 text-[11px] cursor-pointer"
                    >
                      {tr(lang, "disk.reveal")}
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}

          {tab === "apps" && (
            <div
              className="divide-y max-h-[460px] overflow-y-auto"
              style={{ borderColor: "var(--oc-border)" }}
            >
              {scanData.applications.length === 0 ? (
                <div className="p-8 text-center text-xs" style={{ color: "var(--oc-text-muted)" }}>
                  {tr(lang, "disk.apps.empty")}
                </div>
              ) : (
                scanData.applications.map((app) => (
                  <div
                    key={`${app.name}-${app.location}`}
                    className="px-4 py-2.5 flex items-center justify-between gap-3 text-xs oc-row-hover"
                    style={{ borderColor: "var(--oc-border)" }}
                  >
                    <div className="flex items-center gap-3 min-w-0">
                      <AppIcon name={app.name} src={app.icon_data_url} size={32} />
                      <div className="min-w-0">
                        <div className="font-medium truncate">{app.name}</div>
                        <div className="text-[11px] truncate" style={{ color: "var(--oc-text-muted)" }}>
                          {app.publisher ?? ""} · {app.location}
                        </div>
                      </div>
                    </div>
                    <div className="flex items-center gap-3 shrink-0">
                      <span
                        className="px-2 py-0.5 rounded-[5px] text-[11px] font-medium"
                        style={{
                          backgroundColor: app.measured ? "var(--oc-ok-bg)" : "var(--oc-input)",
                          color: app.measured ? "var(--oc-ok)" : "var(--oc-text-muted)",
                        }}
                      >
                        {app.measured
                          ? tr(lang, "disk.apps.measured")
                          : tr(lang, "disk.apps.estimated")}
                      </span>
                      <span className="font-semibold font-mono tabular-nums w-20 text-right">
                        {formatBytes(app.size, lang)}
                      </span>
                    </div>
                  </div>
                ))
              )}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
