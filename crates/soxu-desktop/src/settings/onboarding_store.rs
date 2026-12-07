//! 首启引导完成标记：与本机 `preferences.json` 同目录的独立 `onboarding.json`。
//!
//! 协议尚未提供 `has_completed_onboarding` 字段（`WAVE-E2-DECISION-1` 已拍板），
//! 迁移前由桌面端本地持久化；所有测试一律使用独立 `TempDir` 夹具，不触碰真实用户目录。

use std::path::PathBuf;

const ONBOARDING_FILE: &str = "onboarding.json";

/// 引导完成标记的本地存储。
#[derive(Clone, Debug, Default)]
pub struct OnboardingStore {
    path: Option<PathBuf>,
    memory_only: bool,
    completed: bool,
}

impl OnboardingStore {
    /// 用给定数据目录构造。本机没有可用目录时，写入会返回失败。
    pub fn new(data_dir: Option<PathBuf>) -> Self {
        Self {
            path: data_dir.map(|dir| dir.join(ONBOARDING_FILE)),
            ..Self::default()
        }
    }

    /// 为测试或预览构造无文件系统访问的内存存储。
    pub fn in_memory() -> Self {
        Self {
            memory_only: true,
            ..Self::default()
        }
    }

    /// 是否已完成引导。
    pub fn completed(&self) -> bool {
        self.completed
    }

    /// 读取本机标记；文件缺失或损坏时保持「未完成」。
    pub fn load(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            return;
        };
        self.completed = value
            .get("completed")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
    }

    /// 写入完成标记；落盘失败时如实返回 `false`（不回滚内存态）。
    pub fn mark_completed(&mut self) -> bool {
        self.completed = true;
        self.persist()
    }

    /// 清除完成标记（设置里「重开新手引导」）。
    pub fn reset(&mut self) -> bool {
        self.completed = false;
        self.persist()
    }

    fn persist(&self) -> bool {
        if self.memory_only {
            return true;
        }
        let Some(path) = &self.path else {
            return false;
        };
        let payload = serde_json::json!({ "version": 1, "completed": self.completed });
        let Ok(bytes) = serde_json::to_vec_pretty(&payload) else {
            return false;
        };
        let Some(parent) = path.parent() else {
            return false;
        };
        if std::fs::create_dir_all(parent).is_err() {
            return false;
        }
        let staged = path.with_extension("json.tmp");
        if std::fs::write(&staged, &bytes).is_err() {
            let _ = std::fs::remove_file(&staged);
            return false;
        }
        if std::fs::rename(&staged, path).is_err() {
            let _ = std::fs::remove_file(&staged);
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, ErrorKind};
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> io::Result<Self> {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let root = std::env::temp_dir();
            loop {
                let id = NEXT.fetch_add(1, Ordering::Relaxed);
                let path = root.join(format!("soxu-onboarding-{}-{id}", std::process::id()));
                match std::fs::create_dir(&path) {
                    Ok(()) => return Ok(Self(path)),
                    Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(error),
                }
            }
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn completion_flag_roundtrips_in_isolated_directory() {
        let dir = TempDir::new().expect("夹具目录");
        let mut store = OnboardingStore::new(Some(dir.path().to_owned()));
        store.load();
        assert!(!store.completed(), "缺失文件按未完成处理");
        assert!(store.mark_completed());
        let mut reloaded = OnboardingStore::new(Some(dir.path().to_owned()));
        reloaded.load();
        assert!(reloaded.completed());
        assert!(reloaded.reset());
        let mut third = OnboardingStore::new(Some(dir.path().to_owned()));
        third.load();
        assert!(!third.completed(), "重置后重新打开必须再次引导");
    }

    #[test]
    fn malformed_file_falls_back_to_incomplete() {
        let dir = TempDir::new().expect("夹具目录");
        std::fs::write(dir.path().join(ONBOARDING_FILE), b"not-json").expect("占位文件");
        let mut store = OnboardingStore::new(Some(dir.path().to_owned()));
        store.load();
        assert!(!store.completed());
    }

    #[test]
    fn unwritable_directory_reports_failure() {
        let dir = TempDir::new().expect("夹具目录");
        std::fs::create_dir(dir.path().join(ONBOARDING_FILE)).expect("目录占位");
        let mut store = OnboardingStore::new(Some(dir.path().to_owned()));
        assert!(!store.mark_completed(), "目录占位时必须如实报错");
        assert!(
            !OnboardingStore::new(None).mark_completed(),
            "无目录不得声称已保存"
        );
    }

    #[test]
    fn in_memory_completion_is_isolated_from_other_instances() {
        let mut store = OnboardingStore::in_memory();
        assert!(store.mark_completed());
        store.load();
        assert!(store.completed());
        assert!(!OnboardingStore::in_memory().completed());
        assert!(store.reset());
        assert!(!store.completed());
    }
}
