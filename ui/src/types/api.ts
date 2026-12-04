export type Language = "fr" | "en";

export type RiskLevel = "Safe" | "Recommended" | "ExpertOnly";

export type PluginCategory =
  | "System"
  | "Browser"
  | "Applications"
  | "Registry"
  | "Advanced";

export type ItemType = "File" | "Directory" | "RegistryKey" | "RegistryValue";

export interface CleanableItem {
  id: string;
  path: string;
  size: number;
  description: string;
  risk_level: RiskLevel;
  item_type: ItemType;
  last_access_time: string | null;
  parent_plugin_id: string | null;
  duplicate_group_id: string | null;
  original_path: string | null;
}

export interface SmartScanResult {
  plugin_id: string;
  plugin_name: string;
  items: CleanableItem[];
  total_size: number;
  error: string | null;
}

export interface SmartCleanResult {
  items_cleaned: number;
  bytes_freed: number;
  errors: string[];
}

export interface OperationResult {
  success: boolean;
  message: string;
  transaction_id: string;
  items_processed: number | null;
  bytes_recovered: number | null;
  backup_id: string | null;
}

export interface ScanReport {
  items: CleanableItem[];
  errors: string[];
}

export interface PluginDescriptor {
  id: string;
  name: string;
  description: string;
  category: PluginCategory;
  available: boolean;
}

export interface BrowserOptionsDto {
  include_cache: boolean;
  include_code_cache: boolean;
  include_gpu_cache: boolean;
  include_service_workers: boolean;
  include_cookies: boolean;
  include_history: boolean;
  include_favicons: boolean;
}

export interface DevOptionsDto {
  scan_node_modules: boolean;
  scan_docker: boolean;
  scan_npm_cache: boolean;
  scan_yarn_cache: boolean;
  scan_nuget_cache: boolean;
  scan_pip_cache: boolean;
  scan_gradle_cache: boolean;
  scan_vs_code: boolean;
  scan_discord: boolean;
  scan_spotify: boolean;
  scan_teams: boolean;
  scan_jetbrains: boolean;
  scan_ai_tools: boolean;
}

export interface CleanOptionsDto {
  browser: BrowserOptionsDto;
  dev: DevOptionsDto;
}

export interface ScheduleConfigDto {
  enabled: boolean;
  time: string;
  days: [boolean, boolean, boolean, boolean, boolean, boolean, boolean];
  low_risk_only: boolean;
  backup: boolean;
  plugin_ids: string[];
}

export interface AppPreferences {
  language: Language;
  dark_mode: boolean;
  accent: number;
  accent_hex?: string | null;
  low_space_threshold: number;
  background_updates: boolean;
  exclusions: string[];
  schedule: ScheduleConfigDto;
}

export interface UnfinishedTransactionDto {
  id: string;
  created_at: string;
  operation_count: number;
}

export interface LowSpaceAlertDto {
  drive: string;
  free_percent: number;
  free_bytes: number;
  total_bytes: number;
}

export interface SystemDriveInfo {
  drive: string;
  free_bytes: number;
  total_bytes: number;
  file_system: string;
}

export interface AppBootstrap {
  version: string;
  preferences: AppPreferences;
  import_message: string | null;
  journal_notice: string | null;
  unfinished_transactions: UnfinishedTransactionDto[];
  system_drive: SystemDriveInfo | null;
  low_space_alert: LowSpaceAlertDto | null;
  schedule_status: ScheduleStatusDto;
}

export interface ScheduleStatusDto {
  supported: boolean;
  task_exists: boolean;
  next_run: string | null;
  last_run_at: string | null;
  last_run_files: number | null;
  last_run_errors: number | null;
}

export type HealthSeverity = "Ok" | "Advice" | "Warning" | "Critical";

export interface HealthFinding {
  id: string;
  severity: HealthSeverity;
  title: string;
  detail: string;
  recommendation: string;
  action: string | null;
  reclaimable_bytes: number | null;
  title_key: string | null;
  detail_key: string | null;
  recommendation_key: string | null;
  args: Array<string | number> | null;
}

export interface HealthSection {
  id: string;
  title: string;
  score: number;
  max_score: number;
  measured: boolean;
  findings: HealthFinding[];
}

export interface HealthReport {
  score: number;
  max_score: number;
  grade: string;
  sections: HealthSection[];
  findings: HealthFinding[];
  reclaimable_bytes: number;
}

export interface HealthDisk {
  name: string;
  total_bytes: number;
  free_bytes: number;
}

export interface HealthMetricsDto {
  disks: HealthDisk[];
  total_memory_bytes: number;
  available_memory_bytes: number;
  uptime_secs: number;
  recycle_bin_bytes: number;
  recycle_bin_items: number;
  enabled_startup_items: number;
  disabled_startup_items: number;
  temporary_bytes: number;
  temporary_items: number;
  browser_cache_bytes: number;
  browser_cache_items: number;
  reboot_pending: boolean;
}

export interface SpaceTrendPoint {
  date: string;
  free_bytes: number;
}

export interface SpaceTrendResult {
  drive: string;
  latest_free_bytes: number | null;
  delta_bytes: number | null;
  points: SpaceTrendPoint[];
}

export interface CleanupHistoryDto {
  cleanups: number;
  files: number;
  bytes: number;
  last_cleanup_utc: string | null;
}

export interface HealthQuickSnapshot {
  os_name: string;
  os_version: string;
  cpu_name: string;
  logical_processors: number;
  total_memory_bytes: number;
  available_memory_bytes: number;
  uptime_secs: number;
  disks: SystemDriveInfo[];
  recycle_items: number;
  recycle_bytes: number;
  enabled_startup_count: number;
  disabled_startup_count: number;
  reboot_pending: boolean;
  history: CleanupHistoryDto;
  trend: SpaceTrendResult;
}

export interface HealthFullResult {
  report: HealthReport;
  metrics: HealthMetricsDto;
  history: CleanupHistoryDto;
  trend: SpaceTrendResult;
  recycle_items: number;
}

export interface DiskUsageNode {
  name: string;
  full_path: string;
  is_file: boolean;
  size: number;
  direct_file_bytes: number;
  file_count: number;
  directory_count: number;
  other_file_count: number;
  skipped_entries: number;
  is_protected: boolean;
  last_write_time: string | null;
  children: DiskUsageNode[];
}

export interface ExtensionUsage {
  extension: string;
  size: number;
  count: number;
}

export interface DiskUsageResult {
  root: DiskUsageNode;
  total_size: number;
  total_files: number;
  total_directories: number;
  skipped_entries: number;
  largest_files: DiskUsageNode[];
  extensions: ExtensionUsage[];
}

export interface InstalledSpaceEntry {
  name: string;
  publisher: string | null;
  location: string;
  size: number;
  measured: boolean;
  icon_data_url?: string | null;
}

export interface DiskScanDto {
  result: DiskUsageResult;
  applications: InstalledSpaceEntry[];
}

export interface TreemapTile {
  key: string;
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface StartupEntry {
  name: string;
  command: string;
  location: string;
  hive: string;
  impact: "low" | "medium" | "high" | string;
  value_type: string;
  registry_key: string;
  restore_key: string;
  icon_data_url?: string | null;
}

export interface StartupListDto {
  enabled: StartupEntry[];
  disabled: StartupEntry[];
}

export interface InstalledProgram {
  name: string;
  version: string | null;
  publisher: string | null;
  install_location: string | null;
  uninstall_string: string | null;
  estimated_size_bytes: number | null;
  machine_wide: boolean;
  is_64_bit: boolean;
  icon_path: string | null;
  icon_data_url?: string | null;
}

export interface WingetUpgradeItem {
  id: string;
  name: string;
  current_version: string;
  available_version: string;
  source: string;
  has_unknown_version: boolean;
  name_truncated: boolean;
  icon_data_url?: string | null;
}

export interface WingetUpgradeList {
  items: WingetUpgradeItem[];
  warnings: string[];
  exit_code: number;
  parse_failed: boolean;
}

export interface WingetUpgradeTarget {
  id: string;
  source: string;
  scope: string;
  include_unknown: boolean;
}

export interface WingetPackageUpdate {
  id: string;
  phase: string;
  exit_code: number;
  message: string | null;
}

export interface WingetBatchResult {
  packages: WingetPackageUpdate[];
  succeeded: number;
  failed: number;
  cancelled: number;
}

export interface AppUpdateInfo {
  version: string;
  notes: string;
  zip_name: string;
  zip_url: string;
  manifest_url: string | null;
  staged_dir?: string | null;
}

export interface SecureDeleteOutcome {
  deleted: number;
  skipped: string[];
}

export interface BackupInfo {
  backup_id: string;
  original_path: string;
  backup_path: string;
  created_at: string;
  size: number;
  content_hash: string;
}

export interface BackupIssue {
  backup_id: string | null;
  directory: string;
  reason: string;
}

export interface BackupInventoryDto {
  backups: BackupInfo[];
  issues: BackupIssue[];
  key_available: boolean;
  has_recovery_code: boolean;
  quarantine_root: string;
}

export interface BatchOutcomeDto {
  succeeded: number;
  failed: number;
  details: string[];
}

export interface JobProgressEvent {
  job: string;
  progress: number;
  label?: string;
}
