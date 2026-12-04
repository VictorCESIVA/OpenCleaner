import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import type {
  AppBootstrap,
  AppPreferences,
  AppUpdateInfo,
  BackupInventoryDto,
  BatchOutcomeDto,
  CleanOptionsDto,
  CleanableItem,
  DiskScanDto,
  HealthFullResult,
  HealthQuickSnapshot,
  InstalledProgram,
  JobProgressEvent,
  OperationResult,
  PluginDescriptor,
  ScanReport,
  ScheduleConfigDto,
  ScheduleStatusDto,
  SecureDeleteOutcome,
  SmartCleanResult,
  SmartScanResult,
  StartupEntry,
  StartupListDto,
  SystemDriveInfo,
  TreemapTile,
  WingetBatchResult,
  WingetUpgradeList,
  WingetUpgradeTarget,
} from "../types/api";

export const api = {
  getAppBootstrap: () => invoke<AppBootstrap>("get_app_bootstrap"),
  runRecovery: () => invoke<string>("run_recovery"),
  getPreferences: () => invoke<AppPreferences>("get_preferences"),
  savePreferences: (preferences: AppPreferences) => invoke<void>("save_preferences", { preferences }),
  cancelOperation: () => invoke<void>("cancel_operation"),
  revealInExplorer: (path: string) => invoke<void>("reveal_in_explorer", { path }),

  getSystemDriveInfo: () => invoke<SystemDriveInfo | null>("get_system_drive_info"),
  smartAnalyze: () => invoke<SmartScanResult[]>("smart_analyze"),
  smartClean: (createBackup: boolean) => invoke<SmartCleanResult>("smart_clean", { createBackup }),

  listPlugins: (language?: string) => invoke<PluginDescriptor[]>("list_plugins", { language }),
  getCleanOptions: () => invoke<CleanOptionsDto>("get_clean_options"),
  setCleanOptions: (options: CleanOptionsDto) => invoke<void>("set_clean_options", { options }),
  detailedAnalyze: (pluginIds: string[]) => invoke<ScanReport>("detailed_analyze", { pluginIds }),
  detailedClean: (items: CleanableItem[], createBackup: boolean) =>
    invoke<OperationResult[]>("detailed_clean", { items, createBackup }),
  exportScanReport: (items: CleanableItem[]) => invoke<string>("export_scan_report", { items }),

  healthQuickSnapshot: () => invoke<HealthQuickSnapshot>("health_quick_snapshot"),
  healthFullAnalyze: () => invoke<HealthFullResult>("health_full_analyze"),
  healthExport: () => invoke<string>("health_export"),
  emptyRecycleBin: () => invoke<string>("empty_recycle_bin"),
  flushDns: () => invoke<string>("flush_dns"),

  listDrivesInfo: () => invoke<SystemDriveInfo[]>("list_drives_info"),
  diskScan: (path: string) => invoke<DiskScanDto>("disk_scan", { path }),
  computeTreemap: (items: Array<{ key: string; value: number }>, width: number, height: number) =>
    invoke<TreemapTile[]>("compute_treemap", { items, width, height }),

  duplicatesScan: (root: string) => invoke<CleanableItem[]>("duplicates_scan", { root }),
  duplicatesClean: (items: CleanableItem[], createBackup: boolean) =>
    invoke<OperationResult>("duplicates_clean", { items, createBackup }),

  privacyScan: () => invoke<ScanReport>("privacy_scan"),
  privacyClean: (items: CleanableItem[], createBackup: boolean) =>
    invoke<OperationResult[]>("privacy_clean", { items, createBackup }),

  startupList: () => invoke<StartupListDto>("startup_list"),
  startupSetEnabled: (entry: StartupEntry, enable: boolean) =>
    invoke<void>("startup_set_enabled", { entry, enable }),

  installedProgramsList: () => invoke<InstalledProgram[]>("installed_programs_list"),
  uninstallProgram: (program: InstalledProgram) => invoke<void>("uninstall_program", { program }),

  wingetCheck: () => invoke<WingetUpgradeList>("winget_check"),
  wingetUpgrade: (targets: WingetUpgradeTarget[]) => invoke<WingetBatchResult>("winget_upgrade", { targets }),
  appUpdateCheck: () => invoke<AppUpdateInfo | null>("app_update_check"),
  appUpdateDownload: (update: AppUpdateInfo) => invoke<string>("app_update_download", { update }),
  appUpdateInstall: (stagedDir: string) => invoke<void>("app_update_install", { stagedDir }),

  shredFiles: (paths: string[], passes: number) =>
    invoke<SecureDeleteOutcome>("shred_files", { paths, passes }),

  backupInventory: () => invoke<BackupInventoryDto>("backup_inventory"),
  backupRestore: (backupIds: string[]) => invoke<BatchOutcomeDto>("backup_restore", { backupIds }),
  backupDelete: (backupIds: string[]) => invoke<BatchOutcomeDto>("backup_delete", { backupIds }),
  backupGetRecoveryCode: (regenerate: boolean) =>
    invoke<string | null>("backup_get_recovery_code", { regenerate }),
  backupRecoverKey: (code: string) => invoke<boolean>("backup_recover_key", { code }),

  exclusionsList: () => invoke<string[]>("exclusions_list"),
  exclusionsAdd: (path: string) => invoke<string[]>("exclusions_add", { path }),
  exclusionsRemove: (path: string) => invoke<string[]>("exclusions_remove", { path }),
  scheduleSave: (schedule: ScheduleConfigDto, confirmReplace: boolean) =>
    invoke<ScheduleStatusDto>("schedule_save", { schedule, confirmReplace }),
};

export function onJobProgress(handler: (event: JobProgressEvent) => void): Promise<UnlistenFn> {
  return listen<JobProgressEvent>("job:progress", (e) => handler(e.payload));
}

export async function pickFolder(title?: string): Promise<string | null> {
  const res = await open({ directory: true, multiple: false, title });
  return typeof res === "string" ? res : null;
}

export async function pickFiles(title?: string): Promise<string[]> {
  const res = await open({ directory: false, multiple: true, title });
  if (!res) return [];
  return Array.isArray(res) ? res : [res];
}

export const windowControls = {
  minimize: () => getCurrentWindow().minimize(),
  toggleMaximize: () => getCurrentWindow().toggleMaximize(),
  close: () => getCurrentWindow().close(),
  isMaximized: () => getCurrentWindow().isMaximized(),
};
