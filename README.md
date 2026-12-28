# fwd-deck

[![Check](https://github.com/oiekjr/fwd-deck/actions/workflows/check.yml/badge.svg)](https://github.com/oiekjr/fwd-deck/actions/workflows/check.yml)
[![Release](https://img.shields.io/github/v/release/oiekjr/fwd-deck)](https://github.com/oiekjr/fwd-deck/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

`fwd-deck` は、SSH のローカルポートフォワーディング設定を名前とタグで管理する CLI と macOSアプリです。  
設定ファイルに定義した複数の SSHトンネルを、起動、停止、状態確認、自動回復までまとめて扱えます。

![Fwd Deck dashboard](docs/assets/fwd-deck-dashboard.png)

## Features

- `name` と `tag` による SSHトンネル管理
- ローカル設定とグローバル設定の統合読み込み
- Git で共有できるポートフォワーディング設定ファイル
- ローカル設定を環境ごとに差し替える `fwd-deck.override.toml`
- CLI と macOSアプリからの起動、停止、状態確認
- macOS のメニューバーでトンネルの起動状況を確認（すべて停止中は横棒、1つでも起動中なら右矢印）
- stale状態のトンネルの復旧と監視
- 既存の SSHコマンドからのトンネル設定取り込み
- JSON出力、シェル補完、設定検証、実行環境診断

## Install

macOS では Homebrew tap から CLI と macOSアプリをインストールできます。

```sh
brew install oiekjr/tap/fwd-deck
brew install --cask oiekjr/tap/fwd-deck-app
```

macOSアプリは当面、個人利用向けの未署名アプリとして配布します。  
Gatekeeper で起動が止まる場合は、方法1の `Open Anyway` から許可する方法を推奨します。

方法1: 一度起動を試した後に、`System Settings > Privacy & Security > Security > Open Anyway` から許可します。  
方法2: Finder で `/Applications/Fwd Deck.app` を右クリックし、`Open` を選択します。

## Update

更新前に旧版で起動したトンネルを停止してください。
旧版の状態ファイルにはプロセスの照合に必要な情報がないため、新版では起動中の旧トンネルを停止できません。
更新後は CLI とアプリのバージョンをそろえ、接続設定を確認して手動で起動してください。

Homebrew でインストール済みの CLI と macOSアプリは、Homebrew の情報を更新してから対象ごとにアップグレードします。

```sh
brew update
brew upgrade fwd-deck
brew upgrade --cask fwd-deck-app
```

CLI または macOSアプリのどちらか一方だけを更新する場合は、対象の `brew upgrade` だけを実行してください。
macOSアプリが起動中の場合は、終了してから `brew upgrade --cask fwd-deck-app` を実行します。  
更新後のバージョンは次のコマンドで確認できます。

```sh
fwd-deck --version
brew list --cask --versions fwd-deck-app
```

`fwd-deck --version` は GitHub Releases の最新安定版も短時間確認し、新しいバージョンが公開されている場合だけ release URL と CLI更新コマンドを表示します。

## Quick Start

CLI で始める場合は、まずローカル設定ファイルを作成します。

```sh
cp fwd-deck.example.toml fwd-deck.toml
```

macOSアプリを初めて起動した場合は、グローバル設定が未作成であれば `~/.config/fwd-deck/config.toml` に同じ example 設定を自動作成します。

`fwd-deck.toml` を自分の SSH接続先に合わせて編集し、設定と実行環境を確認します。  
既存の SSHコマンドを使う場合は、`config import-ssh` で `-L` を設定ファイルへ取り込めます。

チームで `fwd-deck.toml` を共有しつつ自分の環境だけ一部を変更する場合は、同じディレクトリに `fwd-deck.override.toml` を作成します。  
たとえば共有設定のポート番号が自分の環境で競合する場合、`name` が一致するローカルトンネルの `local_port` だけを差し替えられます。  
`fwd-deck.override.toml` は Git の管理対象から除外してください。

```toml
[[tunnels]]
name = "dev-db"
local_port = 25432
```

```sh
fwd-deck config import-ssh --scope local --name-prefix db -- ssh -N -L 15432:dev-db.example.com:5432 -L 15433:prod-db.example.com:5432 ec2-user@bastion.example.com
fwd-deck validate
fwd-deck doctor
```

登録済みトンネルを確認し、SSH を起動する前に実行予定を確認します。

```sh
fwd-deck list
fwd-deck start dev-db --dry-run
```

現在のディレクトリを macOSアプリの Workspace として開く場合は `open` を使います。  
macOSアプリが未インストールの場合は、先に Homebrew cask からインストールしてください。

```sh
fwd-deck open
fwd-deck open ~/projects/my-service
```

既存アプリが起動中の場合は、既存ウィンドウで Workspace を切り替えます。  
切り替え時は旧 Workspace の localスコープのトンネルを停止し、globalスコープのトンネルは維持します。

アプリ終了時は、受付済みのトンネル操作の完了を待ってから停止対象を確認します。  
終了確認中は新しい操作を受け付けず、自動復旧も一時停止します。  
終了をキャンセルすると操作の受付と自動復旧を再開します。

ウィンドウが非表示になるとダッシュボードの定期更新を停止し、再表示時に最新の状態を取得します。
メニューバーの監視は非表示中も5秒間隔で続きます。
設定や状態ファイルに変更がなく、起動中のトンネルが引き続き待ち受けている場合は表示の再計算を省きます。
自動復旧の対象が複数ある場合は状態ファイルごとに最大4件ずつ再起動します。

Auto recover は前回起動時の SSH接続先、ユーザー、秘密鍵の指定、待受アドレス、転送先、各ポートが現在の設定と一致する場合だけ再接続します。
共有設定や個人用の上書きでこれらが変わると、対象のトンネルだけ自動復旧を保留します。
新しい設定を確認して手動で起動すると、その設定で自動復旧を再開します。
説明やタグだけの変更では再承認は不要です。
照合対象は fwd-deck の設定値です。
SSH設定ファイル内のエイリアスの変更や同じパスにある鍵の差し替えは検知しません。

アプリ表示中は `Cmd+R` または `Ctrl+R` で Dashboard を再読み込みできます。
ローカルトンネルの編集画面では、個人用の `Personal override` と共有用の `Shared config` を切り替えられます。  
ローカルトンネルは、`fwd-deck.toml` 本体または local override のどちらで `enabled = false` にしても、`Disabled` として一覧に残ります。  
local override が適用されている場合だけ、`Overridden` バッジを表示します。

シンボリックリンクの設定ファイルは、参照先がない場合や、参照先が空またはコメントだけの場合にトンネルの追加と `Personal override` の保存を拒否します。

問題がなければトンネルを起動し、状態を確認します。

```sh
fwd-deck start dev-db
fwd-deck status
```

停止する場合は `stop` を使います。

```sh
fwd-deck stop dev-db
```

## AI Agent Skills

Codex・Claude Code から CLI を使うための英文スキル [fwd-deck-cli](skills/fwd-deck-cli/SKILL.md) を公開しています。  
トンネルの設定、起動、停止、状態確認、復旧、診断を案内します。

`fwd-deck` CLI は [Install](#install) の手順で別途インストールしてください。  
スキルの導入には Node.js 22.20.0 以降が必要です。

利用するツールのコマンドを実行すると、全プロジェクトで使えるユーザー個人の領域へ導入します。

```sh
# Codex
npx skills add oiekjr/fwd-deck --skill fwd-deck-cli --agent codex --global

# Claude Code
npx skills add oiekjr/fwd-deck --skill fwd-deck-cli --agent claude-code --global
```

`--skill fwd-deck-cli` は CLI利用者向けのスキルだけを指定します。
導入方法の詳細は [Skills CLI](https://github.com/vercel-labs/skills#install-a-skill) を参照してください。

導入後は、たとえば Codex では `$fwd-deck-cli 設定済みトンネルを確認してください`、Claude Code では `/fwd-deck-cli 設定済みトンネルを確認してください` と依頼できます。  
CLI利用の依頼に応じて、各ツールがスキルを自動で選択することもできます。

## Development

変更後は次のコマンドで整形とチェックを実行します。

```sh
task fmt
task app:format
task check
```

`task check` には Rust と画面側の回帰テストを含みます。  
画面側のコマンド制御だけを検証する場合は `task app:test` を実行します。

配布版の CSP は同梱リソースとアプリ内通信を許可し、設定画面のスクロール制御に使うスタイルをハッシュで許可します。
依存関係の更新時は設定画面で CSP違反が発生しないことを確認してください。

リリースではビルド、公開、Homebrew tap の更新を別々のジョブで実行します。
ビルドはリポジトリの読み取り権限で実行し、公開ジョブだけに `contents: write` を付与します。
公開前に成果物のダイジェストと各配布ファイルの SHA-256 を照合します。
Homebrew tap への書き込みには専用トークンを使用します。

Homebrew tap の更新ジョブでは Homebrew 本体と core 定義を更新し、ジョブの実行環境で `brew trust oiekjr/tap` を実行します。
生成した Formula と Cask は `brew style`、全 OS・アーキテクチャの `brew readall`、`brew audit` で検査します。
いずれかが失敗した場合、Homebrew tap への更新は送信しません。

## Documentation

CLIコマンド、設定ファイル、JSON出力の詳細は [CLI Reference](docs/cli.md) を参照してください。

セキュリティ報告の方針は [Security Policy](SECURITY.md) を参照してください。

## License

MIT License で公開しています。  
詳細は [LICENSE](LICENSE) を参照してください。
