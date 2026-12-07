use mcpax::model::{ServerEntry, TransportConfig};
use mcpax::transport::{DirectTransportFactory, TransportFactory};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;
use tempfile::TempDir;

fn compile_mock_mcp(out_dir: &TempDir) -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let src = manifest_dir.join("tests/fixtures/mock_mcp.rs");
    let exe_name = if cfg!(windows) {
        "mock_mcp.exe"
    } else {
        "mock_mcp"
    };
    let out_bin = out_dir.path().join(exe_name);
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let status = Command::new(rustc)
        .current_dir(&manifest_dir)
        .arg(&src)
        .arg("-o")
        .arg(&out_bin)
        .status()
        .expect("invoke rustc for mock_mcp");
    assert!(status.success(), "rustc failed compiling mock_mcp");
    out_bin
}

fn mock_server_entry(bin: &PathBuf) -> ServerEntry {
    ServerEntry {
        name: "mock".to_string(),
        transport: TransportConfig::Stdio {
            command: bin.to_string_lossy().to_string(),
            args: vec![],
            env: BTreeMap::new(),
            cwd: None,
        },
        sources: vec!["test".to_string()],
        def_hash: "0000111122223333".to_string(),
    }
}

#[cfg(windows)]
fn is_pid_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut code);
        CloseHandle(handle);
        ok != 0 && code == STILL_ACTIVE as u32
    }
}

#[cfg(unix)]
fn is_pid_alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[tokio::test]
async fn stdio_handles_noisy_stdout_and_kills_grandchild_on_close() {
    let dir = TempDir::new().unwrap();
    let bin = compile_mock_mcp(&dir);
    let entry = mock_server_entry(&bin);
    let factory = DirectTransportFactory::new(Duration::from_secs(10));

    let mut session = factory.connect(&entry).await.unwrap();
    let tools = session.list_tools().await.unwrap();
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[0].name, "echo");

    let echo_res = session
        .call_tool("echo", json!({ "msg": "hello" }))
        .await
        .unwrap();
    assert!(echo_res.content[0].text.as_deref().unwrap().contains("hello"));

    let sleeper_res = session.call_tool("spawn_sleeper", json!({})).await.unwrap();
    let parsed: serde_json::Value =
        serde_json::from_str(sleeper_res.content[0].text.as_deref().unwrap()).unwrap();
    let grandchild_pid = parsed["grandchild_pid"].as_u64().unwrap() as u32;
    assert!(is_pid_alive(grandchild_pid), "grandchild should be alive before close");

    session.close().await.unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        !is_pid_alive(grandchild_pid),
        "grandchild PID {grandchild_pid} survived session close!"
    );
}
