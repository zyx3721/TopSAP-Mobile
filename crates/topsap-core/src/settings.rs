//! 应用设置读写，配置保存到应用数据目录。

use std::path::{Path, PathBuf};

use crate::domain::dto::AppSettings;

const FILE_NAME: &str = "settings.json";

fn settings_path(dir: &Path) -> PathBuf {
    dir.join(FILE_NAME)
}

pub fn load(dir: &Path) -> AppSettings {
    let Ok(text) = std::fs::read_to_string(settings_path(dir)) else {
        return AppSettings::default();
    };
    serde_json::from_str::<AppSettings>(&text)
        .map(AppSettings::sanitized)
        .unwrap_or_default()
}

pub fn save(dir: &Path, settings: &AppSettings) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建配置目录失败：{e}"))?;
    let text = serde_json::to_string_pretty(&settings.clone().sanitized())
        .map_err(|e| format!("序列化设置失败：{e}"))?;
    std::fs::write(settings_path(dir), text).map_err(|e| format!("写入设置失败：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "topsap-core-settings-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn 设置读写往返并清洗() {
        let dir = temp_dir("roundtrip");
        let settings = AppSettings {
            gateway: " vpn.example.com ".into(),
            port: 0,
            disabled_routes: vec!["10.1.2.3/8".into()],
            ..Default::default()
        };
        save(&dir, &settings).unwrap();
        let loaded = load(&dir);
        assert_eq!(loaded.gateway, "vpn.example.com");
        assert_eq!(loaded.port, 443);
        assert_eq!(loaded.disabled_routes, vec!["10.0.0.0/8".to_string()]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn 缺失文件返回默认设置() {
        let dir = temp_dir("missing");
        let loaded = load(&dir);
        assert_eq!(loaded.port, 443);
        assert!(loaded.auto_reconnect);
        let _ = std::fs::remove_dir_all(dir);
    }
}
