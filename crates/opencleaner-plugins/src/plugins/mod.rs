//! Concrete plugin implementations.

// Defined before the child modules so textual macro scope makes it available
// to every `SafeFileCleaner` wrapper below.
macro_rules! delegate_cleaner_plugin {
    ($outer:ty) => {
        #[async_trait::async_trait]
        impl opencleaner_contracts::CleanerPlugin for $outer {
            fn id(&self) -> &str {
                self.0.id()
            }
            fn name(&self) -> &str {
                self.0.name()
            }
            fn description(&self) -> &str {
                self.0.description()
            }
            fn category(&self) -> opencleaner_contracts::PluginCategory {
                self.0.category()
            }
            fn max_risk_level(&self) -> opencleaner_contracts::RiskLevel {
                self.0.max_risk_level()
            }
            fn is_available(&self) -> bool {
                self.0.is_available()
            }
            fn requires_admin(&self) -> bool {
                self.0.requires_admin()
            }
            async fn analyze(
                &self,
                progress: Option<opencleaner_contracts::ProgressFn>,
                ct: opencleaner_contracts::CancellationToken,
            ) -> Result<Vec<opencleaner_contracts::CleanableItem>, String> {
                self.0.analyze(progress, ct).await
            }
            async fn clean(
                &self,
                items: &[opencleaner_contracts::CleanableItem],
                backup_manager: &dyn opencleaner_contracts::BackupManager,
                progress: Option<opencleaner_contracts::ProgressFn>,
                ct: opencleaner_contracts::CancellationToken,
            ) -> Result<opencleaner_contracts::OperationResult, String> {
                self.0.clean(items, backup_manager, progress, ct).await
            }
        }
    };
}

pub mod applications;
pub mod browser;
pub mod disk;
pub mod duplicates;
pub mod privacy;
pub mod registry;
pub mod system;

pub use applications::*;
pub use browser::*;
pub use disk::*;
pub use duplicates::*;
pub use privacy::*;
pub use registry::*;
pub use system::*;
