use std::{
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{self, Command, Output},
};

use tempfile::TempDir;

/// list が設定済みトンネルを表示することを検証する
#[test]
fn list_displays_configured_tunnels() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run(["list"]);

    assert!(output.status.success());
    output.assert_stdout_contains("dev-db");
    output.assert_stdout_contains("prod-cache");
    output.assert_stdout_contains("dev,project-a");
}

/// list --tag が指定タグを持つトンネルだけを表示することを検証する
#[test]
fn list_tag_filters_tunnels_by_tag() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run(["list", "--tag", "dev"]);

    assert!(output.status.success());
    output.assert_stdout_contains("dev-db");
    output.assert_stdout_not_contains("prod-cache");
}

/// list が NAME 昇順でトンネルを表示することを検証する
#[test]
fn list_sorts_tunnels_by_id() {
    let workspace = TestWorkspace::new();
    workspace.write_config(unsorted_config());

    let output = workspace.run(["list"]);

    assert!(output.status.success());
    output.assert_stdout_order(["dev-db", "prod-cache"]);
}

/// list --query が description の部分一致でトンネルを表示することを検証する
#[test]
fn list_query_matches_description() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run(["list", "--query", "cache"]);

    assert!(output.status.success());
    output.assert_stdout_contains("prod-cache");
    output.assert_stdout_not_contains("dev-db");
}

/// list --json が設定済みトンネルを JSON で表示することを検証する
#[test]
fn list_json_outputs_configured_tunnels() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run(["--json", "list", "--query", "cache"]);

    assert!(output.status.success());
    let json = output.stdout_json();
    assert_eq!(json["hasConfig"], true);
    assert_eq!(json["tunnels"][0]["name"], "prod-cache");
    assert_eq!(json["tunnels"][0]["localPort"], 16379);
}

/// local override の指定項目と読み込み元が JSON 出力へ反映されることを検証する
#[test]
fn list_json_applies_local_override() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());
    workspace.write_override(
        r#"
[[tunnels]]
name = "dev-db"
description = "My development database"
tags = []
local_port = 25432
"#,
    );

    let output = workspace.run(["--json", "list", "--query", "my development"]);

    assert!(output.status.success());
    let json = output.stdout_json();
    assert_eq!(json["tunnels"][0]["name"], "dev-db");
    assert_eq!(json["tunnels"][0]["description"], "My development database");
    assert_eq!(json["tunnels"][0]["tags"], serde_json::json!([]));
    assert_eq!(json["tunnels"][0]["localPort"], 25432);
    assert_eq!(
        json["tunnels"][0]["overridePath"],
        workspace.override_path_str()
    );
}

/// local override で無効化したトンネルが通常一覧から除外されることを検証する
#[test]
fn list_excludes_tunnel_disabled_by_local_override() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());
    workspace.write_override(
        r#"
[[tunnels]]
name = "dev-db"
enabled = false
"#,
    );

    let output = workspace.run(["list"]);

    assert!(output.status.success());
    output.assert_stdout_not_contains("dev-db");
    output.assert_stdout_contains("prod-cache");
}

/// local設定に存在しない override が警告されても検証は成功することを検証する
#[test]
fn validate_warns_for_unmatched_local_override() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());
    workspace.write_override(
        r#"
[[tunnels]]
name = "missing"
enabled = false
"#,
    );

    let output = workspace.run(["validate"]);

    assert!(output.status.success());
    output.assert_stdout_contains("Configuration is valid with warnings.");
    output.assert_stdout_contains("Override name was not found in local configuration");
}

/// disabled なトンネルが list と list --json から除外されることを検証する
#[test]
fn list_excludes_disabled_tunnels() {
    let workspace = TestWorkspace::new();
    workspace.write_config(disabled_tunnel_config());

    let output = workspace.run(["list"]);

    assert!(output.status.success());
    output.assert_stdout_contains("enabled-db");
    output.assert_stdout_not_contains("disabled-db");

    let output = workspace.run(["--json", "list"]);

    assert!(output.status.success());
    let json = output.stdout_json();
    assert_eq!(
        json["tunnels"].as_array().expect("tunnels is array").len(),
        1
    );
    assert_eq!(json["tunnels"][0]["name"], "enabled-db");
}

/// list --wide が REMOTE の省略有無を切り替えることを検証する
#[test]
fn list_wide_displays_full_remote_host() {
    let workspace = TestWorkspace::new();
    workspace.write_config(long_remote_config());

    let output = workspace.run(["list"]);

    assert!(output.status.success());
    output.assert_stdout_contains("...:5432");
    output.assert_stdout_not_contains(
        "japandb-as.cluster-clpmwhbh0sfa.ap-northeast-1.rds.amazonaws.com:5432",
    );

    let output = workspace.run(["list", "--wide"]);

    assert!(output.status.success());
    output.assert_stdout_contains(
        "japandb-as.cluster-clpmwhbh0sfa.ap-northeast-1.rds.amazonaws.com:5432",
    );
}

/// show が description を含むトンネル詳細を表示することを検証する
#[test]
fn show_displays_tunnel_details() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run(["show", "dev-db"]);

    assert!(output.status.success());
    output.assert_stdout_contains("NAME: dev-db");
    output.assert_stdout_contains("Description: Development database");
    output.assert_stdout_contains("Tags: dev,project-a");
    output.assert_stdout_contains("Connect timeout: 10s");
}

/// show が存在しない NAME を失敗として扱うことを検証する
#[test]
fn show_fails_for_unknown_tunnel_id() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run(["show", "missing"]);

    assert!(!output.status.success());
    output.assert_stderr_contains("No tunnel matched NAME: missing.");
}

/// disabled なトンネルが show の参照対象から除外されることを検証する
#[test]
fn show_does_not_reference_disabled_tunnels() {
    let workspace = TestWorkspace::new();
    workspace.write_config(disabled_tunnel_config());

    let output = workspace.run(["show", "disabled-db"]);

    assert!(!output.status.success());
    output.assert_stderr_contains("No tunnel matched NAME: disabled-db.");
}

/// validate が有効な設定を成功として扱うことを検証する
#[test]
fn validate_succeeds_for_valid_config() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run(["validate"]);

    assert!(output.status.success());
    output.assert_stdout_contains("Configuration is valid.");
}

/// validate --json が検証結果を JSON で表示することを検証する
#[test]
fn validate_json_outputs_validation_report() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run(["--json", "validate"]);

    assert!(output.status.success());
    let json = output.stdout_json();
    assert_eq!(json["hasConfig"], true);
    assert_eq!(json["isValid"], true);
    assert!(
        json["errors"]
            .as_array()
            .expect("errors is array")
            .is_empty()
    );
}

#[test]
fn validate_rejects_option_like_user_in_shared_configuration() {
    let workspace = TestWorkspace::new();
    workspace.write_config(&valid_config().replace("ec2-user", "-invalid"));

    let output = workspace.run(["validate"]);

    assert!(!output.status.success());
    output.assert_stderr_contains("ssh_user");
}

#[test]
fn dry_run_rejects_invalid_forwarding_host_in_override() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());
    workspace.write_override("[[tunnels]]\nname = 'dev-db'\nremote_host = 'db:port'\n");

    let output = workspace.run(["start", "dev-db", "--dry-run"]);

    assert!(!output.status.success());
    output.assert_stderr_contains("remote_host");
    assert!(!workspace.state_path().exists());
}

/// validate が重複 local_port を失敗として扱うことを検証する
#[test]
fn validate_fails_for_duplicate_local_port() {
    let workspace = TestWorkspace::new();
    workspace.write_config(duplicate_local_port_config());

    let output = workspace.run(["validate"]);

    assert!(!output.status.success());
    output.assert_stderr_contains("Configuration has errors.");
    output.assert_stderr_contains("local_port 15432 duplicates dev-db");
}

/// start --dry-run が SSH 起動と状態ファイル更新を行わないことを検証する
#[test]
fn start_dry_run_prints_plan_without_writing_state() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run([
        "--state",
        workspace.state_path_str(),
        "start",
        "--all",
        "--dry-run",
    ]);

    assert!(output.status.success());
    output.assert_stdout_contains("Dry run: no ssh process will be started");
    output.assert_stdout_contains("Detach: enabled");
    output.assert_stdout_contains("Would start tunnel: dev-db");
    output.assert_stdout_contains("Would start tunnel: prod-cache");
    assert!(!workspace.state_path().exists());
}

/// disabled なトンネルが start --all --dry-run から除外されることを検証する
#[test]
fn start_all_dry_run_excludes_disabled_tunnels() {
    let workspace = TestWorkspace::new();
    workspace.write_config(disabled_tunnel_config());

    let output = workspace.run([
        "--state",
        workspace.state_path_str(),
        "start",
        "--all",
        "--dry-run",
    ]);

    assert!(output.status.success());
    output.assert_stdout_contains("Would start tunnel: enabled-db");
    output.assert_stdout_not_contains("disabled-db");
    assert!(!workspace.state_path().exists());
}

/// disabled なトンネルが start --tag --dry-run から除外されることを検証する
#[test]
fn start_tag_dry_run_excludes_disabled_tunnels() {
    let workspace = TestWorkspace::new();
    workspace.write_config(disabled_tunnel_config());

    let output = workspace.run([
        "--state",
        workspace.state_path_str(),
        "start",
        "--tag",
        "dev",
        "--dry-run",
    ]);

    assert!(output.status.success());
    output.assert_stdout_contains("Would start tunnel: enabled-db");
    output.assert_stdout_not_contains("disabled-db");
    assert!(!workspace.state_path().exists());
}

/// start --dry-run --no-detach が非 detach 起動予定を表示することを検証する
#[test]
fn start_dry_run_no_detach_prints_attached_plan() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run([
        "--state",
        workspace.state_path_str(),
        "start",
        "--all",
        "--scope",
        "local",
        "--dry-run",
        "--no-detach",
    ]);

    assert!(output.status.success());
    output.assert_stdout_contains("Detach: disabled");
    output.assert_stdout_contains("Would start tunnel: dev-db");
    output.assert_stdout_contains("Would start tunnel: prod-cache");
    assert!(!workspace.state_path().exists());
}

/// start --dry-run --json が開始予定を JSON で表示することを検証する
#[test]
fn start_dry_run_json_outputs_plan_without_writing_state() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run([
        "--state",
        workspace.state_path_str(),
        "--json",
        "start",
        "dev-db",
        "--dry-run",
    ]);

    assert!(output.status.success());
    let json = output.stdout_json();
    assert_eq!(json["dryRun"], true);
    assert_eq!(json["detach"], true);
    assert_eq!(json["tunnels"][0]["tunnel"]["name"], "dev-db");
    assert!(
        json["tunnels"][0]["command"]
            .as_str()
            .expect("command is string")
            .starts_with("ssh ")
    );
    assert!(!workspace.state_path().exists());
}

/// start --dry-run --json --no-detach が非 detach 指定を JSON で表示することを検証する
#[test]
fn start_dry_run_json_outputs_no_detach_plan() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run([
        "--state",
        workspace.state_path_str(),
        "--json",
        "start",
        "dev-db",
        "--dry-run",
        "--no-detach",
    ]);

    assert!(output.status.success());
    let json = output.stdout_json();
    assert_eq!(json["dryRun"], true);
    assert_eq!(json["detach"], false);
    assert!(!workspace.state_path().exists());
}

/// start の bare name は local を優先し、--scope global で global を選択することを検証する
#[test]
fn start_dry_run_selects_local_by_default_and_global_with_scope() {
    let workspace = TestWorkspace::new();
    let global_config_path = workspace.path().join("global.toml");
    workspace.write_config(&single_tunnel_config("hoge", 22222));
    fs::write(&global_config_path, single_tunnel_config("hoge", 11111))
        .expect("write global configuration");

    let output = workspace.run_with_global_config(
        [
            "--state",
            workspace.state_path_str(),
            "start",
            "hoge",
            "--dry-run",
        ],
        &global_config_path,
    );

    assert!(output.status.success());
    output.assert_stdout_contains("Would start tunnel: hoge");
    output.assert_stdout_contains("Local: 127.0.0.1:22222");

    let output = workspace.run_with_global_config(
        [
            "--state",
            workspace.state_path_str(),
            "start",
            "hoge",
            "--scope",
            "global",
            "--dry-run",
        ],
        &global_config_path,
    );

    assert!(output.status.success());
    output.assert_stdout_contains("Would start tunnel: hoge");
    output.assert_stdout_contains("Local: 127.0.0.1:11111");
}

/// start --all --dry-run が NAME 昇順で開始予定を表示することを検証する
#[test]
fn start_all_dry_run_sorts_tunnels_by_id() {
    let workspace = TestWorkspace::new();
    workspace.write_config(unsorted_config());

    let output = workspace.run([
        "--state",
        workspace.state_path_str(),
        "start",
        "--all",
        "--dry-run",
    ]);

    assert!(output.status.success());
    output.assert_stdout_order([
        "Would start tunnel: dev-db",
        "Would start tunnel: prod-cache",
    ]);
}

/// start --all --exclude-tag が指定タグを持つトンネルを除外することを検証する
#[test]
fn start_all_exclude_tag_dry_run_omits_matching_tunnels() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run([
        "--state",
        workspace.state_path_str(),
        "start",
        "--all",
        "--exclude-tag",
        "prod",
        "--dry-run",
    ]);

    assert!(output.status.success());
    output.assert_stdout_contains("Would start tunnel: dev-db");
    output.assert_stdout_not_contains("Would start tunnel: prod-cache");
    assert!(!workspace.state_path().exists());
}

/// start が起動済みの同一トンネルを成功扱いで報告することを検証する
#[test]
fn start_reports_already_running_tunnel_without_failure() {
    let workspace = TestWorkspace::new();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
    let local_port = listener.local_addr().expect("read listener address").port();
    workspace.write_config(&single_tunnel_config("dev-db", local_port));
    workspace.write_state(&state_file(process::id(), local_port));

    let output = workspace.run(["--state", workspace.state_path_str(), "start", "dev-db"]);

    assert!(output.status.success());
    output.assert_stdout_contains(&format!(
        "Tunnel is already running: dev-db (pid: {})",
        process::id()
    ));
    assert!(
        output.stderr.is_empty(),
        "stderr should be empty\nstdout:\n{}\nstderr:\n{}",
        output.stdout,
        output.stderr
    );
}

/// start が別プロセスによるローカルエンドポイント占有を失敗として扱うことを検証する
#[test]
fn start_fails_when_local_endpoint_is_used_by_untracked_process() {
    let workspace = TestWorkspace::new();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
    let local_port = listener.local_addr().expect("read listener address").port();
    workspace.write_config(&single_tunnel_config("dev-db", local_port));

    let output = workspace.run(["--state", workspace.state_path_str(), "start", "dev-db"]);

    assert!(!output.status.success());
    output.assert_stderr_contains(&format!(
        "Local endpoint is not available: dev-db (127.0.0.1:{local_port})"
    ));
}

/// start が NAME と --tag の同時指定を失敗として扱うことを検証する
#[test]
fn start_fails_when_id_and_tag_are_combined() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run(["start", "dev-db", "--tag", "dev", "--dry-run"]);

    assert!(!output.status.success());
    output.assert_stderr_contains("Cannot combine tunnel NAMEs with --tag.");
}

/// start が --exclude-tag 単独指定を失敗として扱うことを検証する
#[test]
fn start_fails_when_exclude_tag_is_used_without_all() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run(["start", "--exclude-tag", "prod", "--dry-run"]);

    assert!(!output.status.success());
    output.assert_stderr_contains("Cannot use --exclude-tag without --all.");
}

/// start が NAME と --exclude-tag の同時指定を失敗として扱うことを検証する
#[test]
fn start_fails_when_id_and_exclude_tag_are_combined() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run(["start", "dev-db", "--exclude-tag", "prod", "--dry-run"]);

    assert!(!output.status.success());
    output.assert_stderr_contains("Cannot combine --exclude-tag with tunnel NAMEs or --tag.");
}

/// start が --tag と --exclude-tag の同時指定を失敗として扱うことを検証する
#[test]
fn start_fails_when_tag_and_exclude_tag_are_combined() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run([
        "start",
        "--tag",
        "dev",
        "--exclude-tag",
        "prod",
        "--dry-run",
    ]);

    assert!(!output.status.success());
    output.assert_stderr_contains("Cannot combine --exclude-tag with tunnel NAMEs or --tag.");
}

/// --help が日本語の概要、主要コマンド、代表例を表示することを検証する
#[test]
fn help_displays_japanese_overview_commands_and_examples() {
    let workspace = TestWorkspace::new();

    let output = workspace.run(["--help"]);

    assert!(output.status.success());
    output.assert_stdout_contains("設定ファイルに定義したポートフォワーディングを操作する");
    output.assert_stdout_contains("使い方: fwd-deck [OPTIONS] <COMMAND>");
    output.assert_stdout_contains("コマンド:");
    output.assert_stdout_contains("オプション:");
    output
        .assert_stdout_contains("現在または指定ディレクトリを Workspace として macOSアプリを開く");
    output.assert_stdout_contains("設定済みトンネルを一覧表示する");
    output.assert_stdout_contains("設定ファイルを検証する");
    output.assert_stdout_contains("対応コマンドの出力を JSON として表示する");
    output.assert_stdout_contains("ヘルプを表示する");
    output.assert_stdout_contains("バージョンを表示する");
    output.assert_stdout_contains("fwd-deck start dev-db --dry-run");
    output.assert_stdout_not_contains("Usage:");
    output.assert_stdout_not_contains("Commands:");
    output.assert_stdout_not_contains("Options:");
    output.assert_stdout_not_contains("Print help");
    output.assert_stdout_not_contains("Print version");
}

/// open --help が cwd 既定と Workspace 切り替えの説明を表示することを検証する
#[test]
fn open_help_displays_workspace_path_notes() {
    let workspace = TestWorkspace::new();

    let output = workspace.run(["open", "--help"]);

    assert!(output.status.success());
    output.assert_stdout_contains("使い方: fwd-deck open [OPTIONS] [PATH]");
    output.assert_stdout_contains("引数:");
    output.assert_stdout_contains("オプション:");
    output.assert_stdout_contains("PATH を省略すると、現在のディレクトリを Workspace として");
    output.assert_stdout_contains(
        "既存アプリが起動中の場合は、既存ウィンドウで Workspace を切り替えます。",
    );
    output.assert_stdout_contains("旧 Workspace の local トンネルを停止します。");
    output.assert_stdout_contains("対応コマンドの出力を JSON として表示する");
    output.assert_stdout_contains("ヘルプを表示する");
    output.assert_stdout_not_contains("Usage:");
    output.assert_stdout_not_contains("Arguments:");
    output.assert_stdout_not_contains("Options:");
    output.assert_stdout_not_contains("Print supported command output as JSON");
    output.assert_stdout_not_contains("Print help");
}

/// open が存在しない Workspace パスを日本語エラーで拒否することを検証する
#[test]
fn open_fails_for_missing_workspace_with_japanese_error() {
    let workspace = TestWorkspace::new();
    let missing_path = workspace.path().join("missing");
    let missing_path = missing_path
        .to_str()
        .expect("workspace path must be valid UTF-8");

    let output = workspace.run(["open", missing_path]);

    assert!(!output.status.success());
    output.assert_stderr_contains("エラー: Workspace ディレクトリが見つかりません:");
}

/// open が --json 指定を日本語エラーで拒否することを検証する
#[test]
fn open_rejects_json_with_japanese_error() {
    let workspace = TestWorkspace::new();

    let output = workspace.run(["--json", "open"]);

    assert!(!output.status.success());
    output.assert_stderr_contains("エラー: --json はこのコマンドでは利用できません");
}

/// start --help が対話選択、排他制約、dry-run の説明を表示することを検証する
#[test]
fn start_help_displays_selection_constraints_and_dry_run_note() {
    let workspace = TestWorkspace::new();

    let output = workspace.run(["start", "--help"]);

    assert!(output.status.success());
    output.assert_stdout_contains("NAME を省略すると対話選択を表示します。");
    output.assert_stdout_contains("--all、NAME、--tag は同時に指定できません。");
    output.assert_stdout_contains("--exclude-tag <TAG>");
    output.assert_stdout_contains(
        "--exclude-tag は --all と併用し、指定タグを1つでも持つトンネルを除外します。",
    );
    output.assert_stdout_contains("--exclude-tag は NAME、--tag と同時に指定できません。");
    output.assert_stdout_contains(
        "既定では SSH を呼び出し元の端末プロセスグループから切り離します。",
    );
    output.assert_stdout_contains(
        "--no-detach は SSH を呼び出し元と同じプロセスグループで起動します。",
    );
    output.assert_stdout_contains("--dry-run は SSH を起動せず、状態ファイルも更新しません。");
}

/// list --help が tag、query、wide の説明を表示することを検証する
#[test]
fn list_help_displays_filter_and_wide_notes() {
    let workspace = TestWorkspace::new();

    let output = workspace.run(["list", "--help"]);

    assert!(output.status.success());
    output.assert_stdout_contains("--tag は複数指定でき");
    output.assert_stdout_contains("--query は NAME と description");
    output.assert_stdout_contains("--wide は REMOTE の host 部分を省略せずに表示します。");
}

/// config add --help が scope 省略時の対話選択を表示することを検証する
#[test]
fn config_add_help_displays_scope_selection_note() {
    let workspace = TestWorkspace::new();

    let output = workspace.run(["config", "add", "--help"]);

    assert!(output.status.success());
    output.assert_stdout_contains(
        "--scope を省略すると、編集する local または global 設定を対話選択します。",
    );
    output.assert_stdout_contains(
        "local は ./fwd-deck.toml、global は ~/.config/fwd-deck/config.toml",
    );
}

/// config import-ssh が複数 -L を複数トンネルとして追加することを検証する
#[test]
fn config_import_ssh_adds_multiple_tunnels_from_ssh_args() {
    let workspace = TestWorkspace::new();

    let output = workspace.run([
        "config",
        "import-ssh",
        "--scope",
        "local",
        "--name-prefix",
        "imc",
        "--",
        "ssh",
        "-v",
        "-N",
        "-L",
        "localhost:45432:prod-db.example.com:5432",
        "-L",
        "localhost:45433:dev-db.example.com:5432",
        "-o",
        "ConnectTimeout=15",
        "-o",
        "TCPKeepAlive=yes",
        "-i",
        "/tmp/key.pem",
        "-p",
        "22",
        "ec2-user@bastion.example.com",
    ]);

    assert!(output.status.success());
    output.assert_stdout_contains("Imported 2 tunnel(s)");
    output.assert_stderr_contains("TCPKeepAlive");
    let content = fs::read_to_string(workspace.config_path()).expect("read configuration");
    assert!(content.contains("name = \"imc-1\""));
    assert!(content.contains("name = \"imc-2\""));
    assert!(content.contains("tags = [\"imported\"]"));
    assert!(content.contains("local_port = 45432"));
    assert!(content.contains("local_port = 45433"));
    assert!(content.contains("remote_host = \"prod-db.example.com\""));
    assert!(content.contains("identity_file = \"/tmp/key.pem\""));
    assert!(content.contains("connect_timeout_seconds = 15"));
}

/// config import-ssh が --command と任意タグを反映することを検証する
#[test]
fn config_import_ssh_command_supports_no_import_tag_and_custom_tag() {
    let workspace = TestWorkspace::new();

    let output = workspace.run([
        "config",
        "import-ssh",
        "--scope",
        "local",
        "--name",
        "dev-db",
        "--no-import-tag",
        "--tag",
        "dev",
        "--command",
        "ssh -N -L 15432:db.example.com:5432 -l ec2-user bastion.example.com",
    ]);

    assert!(output.status.success());
    let content = fs::read_to_string(workspace.config_path()).expect("read configuration");
    assert!(content.contains("name = \"dev-db\""));
    assert!(content.contains("tags = [\"dev\"]"));
    assert!(!content.contains("imported"));
}

/// config import-ssh が複数 -L と --name の組み合わせを拒否することを検証する
#[test]
fn config_import_ssh_rejects_name_for_multiple_forwards() {
    let workspace = TestWorkspace::new();

    let output = workspace.run([
        "config",
        "import-ssh",
        "--scope",
        "local",
        "--name",
        "db",
        "--command",
        "ssh -L 15432:db.example.com:5432 -L 15433:db2.example.com:5432 user@bastion",
    ]);

    assert!(!output.status.success());
    output.assert_stderr_contains("--name は -L が1つの場合だけ指定できます");
    assert!(!workspace.config_path().exists());
}

/// config import-ssh が設定を含まない参照先を書き換えないことを検証する
#[cfg(unix)]
#[test]
fn config_import_ssh_rejects_link_to_file_without_config() {
    let workspace = TestWorkspace::new();
    let target_path = workspace.temp_dir.path().join("unrelated");
    fs::write(&target_path, "# unrelated\n").expect("write an unrelated file");
    std::os::unix::fs::symlink(&target_path, workspace.config_path()).expect("create a link");

    let output = workspace.run([
        "config",
        "import-ssh",
        "--scope",
        "local",
        "--command",
        "ssh -L 15432:db.example.com:5432 user@bastion",
    ]);

    assert!(!output.status.success());
    output.assert_stderr_contains("Refusing to write through a symbolic link");
    let content = fs::read_to_string(&target_path).expect("read the unrelated file");
    assert_eq!(content, "# unrelated\n");
}

/// config import-ssh が既存 local_port との重複を拒否することを検証する
#[test]
fn config_import_ssh_rejects_existing_local_port_conflict() {
    let workspace = TestWorkspace::new();
    workspace.write_config(single_tunnel_config("existing-db", 15432).as_str());

    let output = workspace.run([
        "config",
        "import-ssh",
        "--scope",
        "local",
        "--name",
        "imported-db",
        "--command",
        "ssh -L 15432:db.example.com:5432 user@bastion",
    ]);

    assert!(!output.status.success());
    output.assert_stderr_contains("local_port は既存トンネルと重複しています");
    let content = fs::read_to_string(workspace.config_path()).expect("read configuration");
    assert!(!content.contains("imported-db"));
}

/// config import-ssh が disabled な既存 local_port との重複を拒否することを検証する
#[test]
fn config_import_ssh_rejects_disabled_existing_local_port_conflict() {
    let workspace = TestWorkspace::new();
    workspace.write_config(disabled_tunnel_config());

    let output = workspace.run([
        "config",
        "import-ssh",
        "--scope",
        "local",
        "--name",
        "imported-db",
        "--command",
        "ssh -L 25432:db.example.com:5432 user@bastion",
    ]);

    assert!(!output.status.success());
    output.assert_stderr_contains("local_port は既存トンネルと重複しています");
    let content = fs::read_to_string(workspace.config_path()).expect("read configuration");
    assert!(!content.contains("imported-db"));
}

/// doctor が設定ファイルなしを失敗として診断することを検証する
#[test]
fn doctor_fails_when_configuration_is_missing() {
    let workspace = TestWorkspace::new();

    let output = workspace.run(["--state", workspace.state_path_str(), "doctor"]);

    assert!(!output.status.success());
    output.assert_stdout_contains("Doctor report");
    output.assert_stdout_contains("[ERROR] Configuration files");
}

/// 人間向け出力ではホームディレクトリ配下のパスをチルダで表示することを検証する
#[test]
fn human_output_shortens_home_paths() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run_with_home(["show", "dev-db"], workspace.path());

    assert!(output.status.success());
    output.assert_stdout_contains("Source: local (~/fwd-deck.toml)");

    let output = workspace.run_with_home(
        [
            "--state",
            workspace.state_path_str(),
            "start",
            "dev-db",
            "--dry-run",
        ],
        workspace.path(),
    );

    assert!(output.status.success());
    output.assert_stdout_contains("State file: ~/state.toml");
}

/// JSON出力ではホームディレクトリ配下のパスを絶対パスのまま保持することを検証する
#[test]
fn json_output_keeps_absolute_home_paths() {
    let workspace = TestWorkspace::new();
    workspace.write_config(valid_config());

    let output = workspace.run_with_home(
        [
            "--state",
            workspace.state_path_str(),
            "--json",
            "start",
            "dev-db",
            "--dry-run",
        ],
        workspace.path(),
    );

    assert!(output.status.success());
    let json = output.stdout_json();
    assert_eq!(json["stateFile"], workspace.state_path_str());
    assert_eq!(
        json["tunnels"][0]["tunnel"]["sourcePath"],
        workspace.config_path_str()
    );
}

/// status が記録PIDによるLISTEN状態をRUNNINGとして表示することを検証する
#[test]
fn status_displays_running_when_tracked_pid_listens_on_local_port() {
    let workspace = TestWorkspace::new();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
    let local_port = listener.local_addr().expect("read listener address").port();
    workspace.write_state(&state_file(process::id(), local_port));

    let output = workspace.run(["--state", workspace.state_path_str(), "status"]);

    assert!(output.status.success());
    output.assert_stdout_contains("dev-db");
    output.assert_stdout_contains("RUNNING");
}

#[cfg(target_os = "macos")]
#[test]
fn status_confirms_running_listener_without_external_commands() {
    let workspace = TestWorkspace::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    workspace.write_state(&state_file(
        process::id(),
        listener.local_addr().unwrap().port(),
    ));

    let output = workspace
        .command(["--state", workspace.state_path_str(), "status"])
        .env("PATH", workspace.path())
        .output()
        .unwrap();
    let output = CommandOutput::from_output(output);

    assert!(output.status.success());
    output.assert_stdout_contains("RUNNING");
}

#[test]
fn recover_reports_each_unavailable_port_in_order() {
    let workspace = TestWorkspace::new();
    let first = TcpListener::bind("127.0.0.1:0").unwrap();
    let second = TcpListener::bind("127.0.0.1:0").unwrap();
    let first_port = first.local_addr().unwrap().port();
    let second_port = second.local_addr().unwrap().port();
    workspace.write_config(&format!(
        "{}\n{}",
        single_tunnel_config("first", first_port),
        single_tunnel_config("second", second_port)
    ));
    let state = format!(
        "{}\n{}",
        state_file(u32::MAX, first_port).replace("dev-db", "first"),
        state_file(u32::MAX, second_port).replace("dev-db", "second")
    );
    workspace.write_state(&state);

    let output = workspace.run(["--state", workspace.state_path_str(), "recover"]);

    assert!(!output.status.success());
    let first_failure = output
        .stderr
        .find("Local endpoint is not available: first")
        .unwrap();
    let second_failure = output
        .stderr
        .find("Local endpoint is not available: second")
        .unwrap();
    assert!(first_failure < second_failure);
    assert_eq!(fs::read_to_string(&workspace.state_path).unwrap(), state);
}

/// status が記録PIDだけ存在する状態をSTALEとして表示することを検証する
#[test]
fn status_displays_stale_when_tracked_pid_does_not_listen_on_local_port() {
    let workspace = TestWorkspace::new();
    let local_port = unused_local_port();
    workspace.write_state(&state_file(process::id(), local_port));

    let output = workspace.run(["--state", workspace.state_path_str(), "status"]);

    assert!(output.status.success());
    output.assert_stdout_contains("dev-db");
    output.assert_stdout_contains("STALE");
    output.assert_stdout_not_contains("RUNNING");
}

struct TestWorkspace {
    temp_dir: TempDir,
    config_path: PathBuf,
    override_path: PathBuf,
    state_path: PathBuf,
}

impl TestWorkspace {
    /// テスト用ワークスペースを初期化する
    fn new() -> Self {
        let temp_dir = TempDir::new().expect("create temporary directory");
        let config_path = temp_dir.path().join("fwd-deck.toml");
        let override_path = temp_dir.path().join("fwd-deck.override.toml");
        let state_path = temp_dir.path().join("state.toml");

        Self {
            temp_dir,
            config_path,
            override_path,
            state_path,
        }
    }

    /// テスト用設定ファイルを書き込む
    fn write_config(&self, content: &str) {
        fs::write(&self.config_path, content).expect("write test configuration");
    }

    /// テスト用 local override ファイルを書き込む
    fn write_override(&self, content: &str) {
        fs::write(&self.override_path, content).expect("write test local override");
    }

    /// テスト用状態ファイルを書き込む
    fn write_state(&self, content: &str) {
        fs::write(&self.state_path, content).expect("write test state");
    }

    /// fwd-deck を一時ワークスペース上で実行する
    fn run<const N: usize>(&self, args: [&str; N]) -> CommandOutput {
        let output = self.command(args).output().expect("run fwd-deck");

        CommandOutput::from_output(output)
    }

    /// ホームディレクトリを差し替えて fwd-deck を一時ワークスペース上で実行する
    fn run_with_home<const N: usize>(&self, args: [&str; N], home: &Path) -> CommandOutput {
        let output = self
            .command(args)
            .env("HOME", home)
            .output()
            .expect("run fwd-deck");

        CommandOutput::from_output(output)
    }

    /// global設定を有効にして fwd-deck を一時ワークスペース上で実行する
    fn run_with_global_config<const N: usize>(
        &self,
        args: [&str; N],
        global_config_path: &Path,
    ) -> CommandOutput {
        let output = self
            .command_with_global_config(args, global_config_path)
            .output()
            .expect("run fwd-deck");

        CommandOutput::from_output(output)
    }

    /// fwd-deck 実行コマンドを初期化する
    fn command<const N: usize>(&self, args: [&str; N]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fwd-deck"));
        command
            .current_dir(self.temp_dir.path())
            .arg("--config")
            .arg(&self.config_path)
            .arg("--no-global")
            .args(args);

        command
    }

    /// global設定を有効にした fwd-deck 実行コマンドを初期化する
    fn command_with_global_config<const N: usize>(
        &self,
        args: [&str; N],
        global_config_path: &Path,
    ) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fwd-deck"));
        command
            .current_dir(self.temp_dir.path())
            .arg("--config")
            .arg(&self.config_path)
            .arg("--global-config")
            .arg(global_config_path)
            .args(args);

        command
    }

    /// 一時ワークスペースのパスを取得する
    fn path(&self) -> &Path {
        self.temp_dir.path()
    }

    /// 設定ファイルのパスを取得する
    fn config_path(&self) -> &Path {
        &self.config_path
    }

    /// 設定ファイルのパスを CLI 引数用文字列として取得する
    fn config_path_str(&self) -> &str {
        self.config_path
            .to_str()
            .expect("configuration path must be valid UTF-8")
    }

    /// local override ファイルのパスを CLI 引数用文字列として取得する
    fn override_path_str(&self) -> &str {
        self.override_path
            .to_str()
            .expect("local override path must be valid UTF-8")
    }

    /// 状態ファイルのパスを取得する
    fn state_path(&self) -> &Path {
        &self.state_path
    }

    /// 状態ファイルのパスを CLI 引数用文字列として取得する
    fn state_path_str(&self) -> &str {
        self.state_path
            .to_str()
            .expect("state path must be valid UTF-8")
    }
}

struct CommandOutput {
    status: std::process::ExitStatus,
    stdout: String,
    stderr: String,
}

impl CommandOutput {
    /// process output を検証しやすい形式へ変換する
    fn from_output(output: Output) -> Self {
        Self {
            status: output.status,
            stdout: String::from_utf8(output.stdout).expect("stdout must be valid UTF-8"),
            stderr: String::from_utf8(output.stderr).expect("stderr must be valid UTF-8"),
        }
    }

    /// stdout に期待文字列が含まれることを検証する
    fn assert_stdout_contains(&self, expected: &str) {
        assert!(
            self.stdout.contains(expected),
            "stdout did not contain {expected:?}\nstdout:\n{}\nstderr:\n{}",
            self.stdout,
            self.stderr
        );
    }

    /// stdout に期待文字列が含まれないことを検証する
    fn assert_stdout_not_contains(&self, unexpected: &str) {
        assert!(
            !self.stdout.contains(unexpected),
            "stdout contained {unexpected:?}\nstdout:\n{}\nstderr:\n{}",
            self.stdout,
            self.stderr
        );
    }

    /// stderr に期待文字列が含まれることを検証する
    fn assert_stderr_contains(&self, expected: &str) {
        assert!(
            self.stderr.contains(expected),
            "stderr did not contain {expected:?}\nstdout:\n{}\nstderr:\n{}",
            self.stdout,
            self.stderr
        );
    }

    /// stdout 内で期待文字列が指定順に現れることを検証する
    fn assert_stdout_order<const N: usize>(&self, expected_values: [&str; N]) {
        let mut offset = 0;

        for expected in expected_values {
            let remaining = &self.stdout[offset..];
            let Some(index) = remaining.find(expected) else {
                panic!(
                    "stdout did not contain {expected:?} after offset {offset}\nstdout:\n{}\nstderr:\n{}",
                    self.stdout, self.stderr
                );
            };

            offset += index + expected.len();
        }
    }

    /// stdout を JSON として解析する
    fn stdout_json(&self) -> serde_json::Value {
        serde_json::from_str(&self.stdout).unwrap_or_else(|error| {
            panic!(
                "stdout was not valid JSON: {error}\nstdout:\n{}\nstderr:\n{}",
                self.stdout, self.stderr
            )
        })
    }
}

/// 有効なテスト用設定を生成する
fn valid_config() -> &'static str {
    r#"
[timeouts]
connect_timeout_seconds = 15
server_alive_interval_seconds = 30
server_alive_count_max = 3
start_grace_milliseconds = 300

[[tunnels]]
name = "dev-db"
description = "Development database"
tags = ["dev", "project-a"]
local_host = "127.0.0.1"
local_port = 15432
remote_host = "127.0.0.1"
remote_port = 5432
ssh_user = "ec2-user"
ssh_host = "bastion.example.com"
ssh_port = 22
identity_file = "~/.ssh/id_ed25519"

[tunnels.timeouts]
connect_timeout_seconds = 10

[[tunnels]]
name = "prod-cache"
description = "Production cache"
tags = ["prod", "project-a"]
local_host = "127.0.0.1"
local_port = 16379
remote_host = "127.0.0.1"
remote_port = 6379
ssh_user = "ec2-user"
ssh_host = "bastion.example.com"
"#
}

/// NAME 順とは逆に記述されたテスト用設定を生成する
fn unsorted_config() -> &'static str {
    r#"
[[tunnels]]
name = "prod-cache"
local_host = "127.0.0.1"
local_port = 16379
remote_host = "127.0.0.1"
remote_port = 6379
ssh_user = "ec2-user"
ssh_host = "bastion.example.com"

[[tunnels]]
name = "dev-db"
local_host = "127.0.0.1"
local_port = 15432
remote_host = "127.0.0.1"
remote_port = 5432
ssh_user = "ec2-user"
ssh_host = "bastion.example.com"
"#
}

/// 長い remote host を持つテスト用設定を生成する
fn long_remote_config() -> &'static str {
    r#"
[[tunnels]]
name = "prod-db"
local_host = "127.0.0.1"
local_port = 15432
remote_host = "japandb-as.cluster-clpmwhbh0sfa.ap-northeast-1.rds.amazonaws.com"
remote_port = 5432
ssh_user = "ec2-user"
ssh_host = "bastion.example.com"
"#
}

/// local_port が重複するテスト用設定を生成する
fn duplicate_local_port_config() -> &'static str {
    r#"
[[tunnels]]
name = "dev-db"
local_port = 15432
remote_host = "127.0.0.1"
remote_port = 5432
ssh_user = "ec2-user"
ssh_host = "bastion.example.com"

[[tunnels]]
name = "dev-cache"
local_port = 15432
remote_host = "127.0.0.1"
remote_port = 6379
ssh_user = "ec2-user"
ssh_host = "bastion.example.com"
"#
}

/// disabled なトンネルを含むテスト用設定を生成する
fn disabled_tunnel_config() -> &'static str {
    r#"
[[tunnels]]
name = "enabled-db"
tags = ["dev"]
local_host = "127.0.0.1"
local_port = 15432
remote_host = "127.0.0.1"
remote_port = 5432
ssh_user = "ec2-user"
ssh_host = "bastion.example.com"

[[tunnels]]
name = "disabled-db"
enabled = false
tags = ["dev"]
local_host = "127.0.0.1"
local_port = 25432
remote_host = "127.0.0.1"
remote_port = 5432
ssh_user = "ec2-user"
ssh_host = "bastion.example.com"
"#
}

/// 単一トンネルのテスト用設定を生成する
fn single_tunnel_config(name: &str, local_port: u16) -> String {
    format!(
        r#"
[[tunnels]]
name = "{name}"
local_host = "127.0.0.1"
local_port = {local_port}
remote_host = "127.0.0.1"
remote_port = 5432
ssh_user = "ec2-user"
ssh_host = "bastion.example.com"
"#
    )
}

/// テスト用状態ファイルを生成する
fn state_file(pid: u32, local_port: u16) -> String {
    format!(
        r#"
[[tunnels]]
name = "dev-db"
pid = {pid}
local_host = "127.0.0.1"
local_port = {local_port}
remote_host = "127.0.0.1"
remote_port = 5432
ssh_user = "ec2-user"
ssh_host = "bastion.example.com"
ssh_port = 22
source_kind = "local"
source_path = "fwd-deck.toml"
started_at_unix_seconds = 1700000000
"#
    )
}

/// 未使用のローカルポート番号を取得する
fn unused_local_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");

    listener.local_addr().expect("read listener address").port()
}
