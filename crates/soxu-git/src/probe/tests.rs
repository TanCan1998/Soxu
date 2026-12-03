use std::io::Write;

use super::*;

#[test]
fn subprocess_fixture() {
    let Ok(mode) = std::env::var("SOXU_GIT_TEST_OUTPUT_MODE") else {
        return;
    };
    let bytes = vec![b'x'; 8192];
    match mode.as_str() {
        "stdout" => {
            std::io::stdout().write_all(&bytes).expect("夹具 stdout");
            std::io::stdout().flush().expect("刷新 stdout");
        }
        "stderr" => {
            std::io::stderr().write_all(&bytes).expect("夹具 stderr");
            std::io::stderr().flush().expect("刷新 stderr");
        }
        "timeout" => {}
        _ => panic!("未知夹具模式"),
    }
    std::thread::sleep(Duration::from_secs(10));
}

fn subprocess(mode: &str) -> Child {
    Command::new(std::env::current_exe().expect("测试原生入口"))
        .args(["--exact", "probe::tests::subprocess_fixture", "--nocapture"])
        .env("SOXU_GIT_TEST_OUTPUT_MODE", mode)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("启动临时子进程")
}

#[tokio::test]
async fn output_overflow_wins_over_timeout_and_reaps_both_streams() {
    for mode in ["stdout", "stderr"] {
        let mut child = subprocess(mode);
        let result = collect_output(&mut child, 4096, Duration::from_secs(3)).await;
        assert!(
            matches!(result, Err(GitError::OutputLimit)),
            "{mode}: {result:?}"
        );
        assert!(child.try_wait().expect("回收后状态").is_some());
        assert!(child.id().is_none(), "超限进程必须已等待回收");
    }
}

#[tokio::test]
async fn timeout_awaits_direct_child_reaping() {
    let mut child = subprocess("timeout");
    let result = collect_output(&mut child, 4096, Duration::from_millis(200)).await;
    assert!(matches!(result, Err(GitError::Timeout)));
    assert!(child.try_wait().expect("回收后状态").is_some());
    assert!(child.id().is_none(), "超时进程必须已等待回收");
}

#[tokio::test]
async fn exact_output_limit_is_not_overflow() {
    assert_eq!(
        read_bounded(b"1234".as_slice(), 4).await.expect("精确上限"),
        b"1234"
    );
    assert!(matches!(
        read_bounded(b"12345".as_slice(), 4).await,
        Err(GitError::OutputLimit)
    ));
}

/// `discover` 的 fail-closed 路径：搜索路径里没有 `git` 时必须回 `GitNotFound`，
/// 而不是回退到任何隐式默认值。用注入搜索路径而不是改进程 `PATH`，
/// 避免与同进程内其它派生 git 的用例竞态。
#[test]
fn discover_without_git_on_search_path_fails_closed() {
    let empty = std::ffi::OsStr::new("");
    assert!(
        matches!(
            GitProbe::discover_in(Some(empty)),
            Err(GitError::GitNotFound)
        ),
        "空搜索路径必须回 GitNotFound"
    );
    assert!(
        matches!(GitProbe::discover_in(None), Err(GitError::GitNotFound)),
        "缺失搜索路径必须回 GitNotFound"
    );

    // 正面对照：真实 PATH 里应当能找到 git（与 discover() 同源）。
    let discovered = GitProbe::discover().expect("夹具环境应当有 git");
    assert!(
        discovered.program().is_file(),
        "解析出的 git 必须是可执行文件"
    );
}
