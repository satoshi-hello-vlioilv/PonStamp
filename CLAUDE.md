# CLAUDE.md

このリポジトリで作業するときの決まり（利用者が決めたこと）。決まりそのものはどのリポジトリでも同じ。
リポジトリごとに違うのは「このリポジトリの形」と「push 前の確かめ」のコマンドだけなので、構成を変えたらそこを直す。

## 返答・報告・解説は、常に日本語で書く

利用者への返答は、どんなに短くても日本語で書く。英語に戻さない。対象は次の全て:

- 返答と解説
- 途中の一言（いま何をしているか）
- 状況報告（CI の結果、PR の状態、定期確認の結果、マージ、exe の配置）
- PR の説明・コミットの説明

## このリポジトリの形

| 場所 | 中身 | 言葉 |
|---|---|---|
| `app/` | 名前の 1 か所の定義 `brand.json`・版と更新履歴 `version.json`・アイコン `stamp.ico` | JSON |
| `core/` | 窓に依らない部品 `ps_core`（名前と版・release.json と名乗りの形・ZIP・指紋・配布と更新・権限と利用状況・保存・印影の描画・日付の書式・登録した印の並び・ものさし）。窓と道具が同じ決まりを使う | Rust |
| `ui/` | 画面と窓（GPUI）。画面・常駐・保存・クリップボード・配布と更新・管理（配布・利用状況・権限）・自己診断。画面を撮る `examples/shoot.rs` も | Rust |
| `tools/` | 開発の道具 `ps-tools`（配る ZIP・版の記録・更新の通し・採点・Windows 向けの確かめ。試験も中に） | Rust |

Rust はワークスペース（最上位の `Cargo.toml`・`Cargo.lock`・`target/`）。道具は `cargo tools <命令>`（`.cargo/config.toml` の別名）で動かす。Python は使わない。

仕組みの説明は `README.md`（使う人・配る人）と `docs/DESIGN.md`（作る人）。

## push の決まり

1. **push の前に、手元で型・構文（typecheck）・lint・test をすべて通す（green にしてから push する）。**
   CI で初めて失敗に気づく push はしない。下の「push 前の確かめ」を全部通してから push する。1 つでも落ちていれば push しない。
   文書だけの変更でも同じ。
2. **レビューの指摘は、1 件ずつ直して push しない。まとめて直し、1 回で push する。**
   届いた指摘をすべて直し、「push 前の確かめ」を通してから 1 回だけ push する。

## push 前の確かめ（CI と同じ物を手元で）

リポジトリの最上位で実行する:

```sh
# 1. 型（Rust のコンパイラが確かめる）
cargo build --locked --workspace
# 2. lint（Rust。Windows だけのコードは Windows 向けでも）
cargo fmt --all --check && cargo clippy --locked --workspace --all-targets -- -D warnings
cargo tools wincheck              # 先に `rustup target add x86_64-pc-windows-msvc`。窓 ui/ を Windows 向けに clippy
# 3. テスト（Rust）
PS_REQUIRE_FONTS=1 cargo test --locked --workspace   # 部品・画面・窓・道具（印影の評価関数・日付・字の大きさ・かすれ・ものさし・版の上げ忘れ・配る ZIP・採点の決め方）
# 4. 本物の窓（画面の無い X の下。Linux では GPUI を Vulkan の lavapipe で動かす）
PONSTAMP_LOCAL_ROOT=$(mktemp -d) PONSTAMP_SELFTEST=/tmp/st.json xvfb-run -a dbus-run-session -- target/debug/PonStamp; cargo tools selftest /tmp/st.json
```

- JavaScript・Python・Node は使わない（2.0.0 で GPUI の画面へ移した）。画面の動きは Rust の試験・自己診断・撮影（`ui/examples/shoot.rs`）から確かめる。
- CI（`.github/workflows/ci.yml`）も同じ物を流す。Rust（clippy）は手元と同じ版（1.100.1）に留める（版が上がると決まりが増え、
  手元で通った物が CI で落ちるため）。上げるときは手元と CI を一緒に上げる。
- 配る物（`app/`・`core/`・`ui/`）の中身を変えたら、版を上げて記録する: `app/version.json` の `version` を上げ、`changelog` の先頭に 1 件足し、
  `cargo tools release --release`（まだ配っていない版を直しただけなら `--amend`）。版を上げ忘れると `tools/src/release.rs` の試験が止める。
- 窓（GPUI）を Linux で作る・動かすには次が要る: `libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libxcb-xkb-dev libxcb1-dev libx11-dev libvulkan-dev mesa-vulkan-drivers libasound2-dev libfontconfig1-dev libfreetype-dev pkg-config fonts-ipafont xvfb dbus-x11 llvm`（`llvm` は Windows 向けの確かめで gpui が使う `llvm-rc`）。
  日本語の字体（`fonts-ipafont`）が無いと印影を測れない。
- Windows だけのコード（`#[cfg(windows)]`）は Linux の確かめではコンパイルされない。変えたときは `cargo tools wincheck` を通す
  （GPUI は Linux から Windows 向けに組めるので、窓全体を Windows 向けに clippy する）。本物の確かめは Windows の CI（`desktop.yml`）。
- 起動・更新・配布の流れ（`core/src/` の `update.rs`・`distribute.rs`・`install.rs`・`place.rs`・`fleet.rs`・`access.rs`、`ui/src/exe/` の `main.rs`・`updater.rs`・`fleet.rs`）を変えたら、`cargo tools verify --exe target/debug/PonStamp` の通しを
  本物の窓で確かめる（Windows は CI。手元の Linux は `xvfb-run -a dbus-run-session --` の下で）。
- 結果は**終了コードと「test result:」「OK / FAILED」の行で**読む。出力の最後の 1 行だけ（`tail -1` など）で判断しない
  （ワークスペースの試験はクレートごとに「test result:」が出て、最後の行は試験の無いクレートのこともある。前は最後の行の後ろに隠れた FAILED を
  見落として、CI で初めて失敗に気づいたことがある）。
- 失敗が残っているときは push しない。直せない理由があるときは、push せずに利用者へ伝える。

## 改良するときは、別のエージェントが現物を撮って採点し、合格点以上の案に決める

UI/UX に限らず、何かを改良するときは、必ず次の順で設計する。案を文章だけで採点しない。案を作った者が自分の案を採点しない。
利用者に選んでもらうのを待たず、この流れで自律的に 1 案に決めて作る。

道具（`tools/`）:

```sh
cargo run -p ponstamp-ui --example shoot -- 出力フォルダ --sizes 1728x1152,1536x864,1280x720 [--scenes 名,名]   # 今の画面を状態ごとに撮る（作った後の前後比較にも）
# 案（5 案以上）は、案ごとに作業用の枝（git worktree）へ最小の変更を入れ、同じ shoot で撮って並べる（案の定義は tools/ui-proposals に記録する）
cargo tools score 採点.json                                              # 合計（加点−減点）・合格点の判定・次にすること
```

撮る大きさは 3 つ: 1728×1152（利用者の PC: 2160×1440・表示倍率 125%）・1536×864（フル HD・125%）・1280×720（表示の下限: フル HD・150%）。

1. 今の物を撮り（`shoot`）、画像を見て、何が使いにくいか・分かりにくいかを、画像で見えたことを根拠に挙げる
   （画面に出ない改良〈速さ・作り・保存の確かさ・精度 など〉は、評価関数を作って動かして測った数を根拠にする）
2. 改良案を**最低 5 案**出す。案の方向（何で解くか: 置き場・見せ方・減らし方・流れの変え方 など）を並べ、偏っていないかを確かめる
3. **採点に渡す前に、案を作った者が自分で画像を見て確かめる**（利用者が決めた。2026-10-17）。案ごとに `shoot` で撮った画像
   （1728・1536・1280）を自分で開き、案の狙いどおりに見えるか・再現の崩れ（切れ・重なり・折り返し・空白・届かない操作）が無いかを見て、
   崩れていれば案の定義を直して撮り直す。確かめたこと・直したことは採点のファイルの回の `"self_check"` に書く（無ければ `cargo tools score` が判定しない）。
   作った後（7）も、採点に渡す前に自分で前後の画像を見て確かめる
4. 採点は**別のエージェント**（Agent。案を作っていない者）に頼む。採点する者は、自分で案ごとに画面を撮り（`shoot`）、
   画像の現物を直接見て採点する（画面に出ない改良は、自分で動かして測る）。採点の物差しは下の加点と減点。結果は採点のファイル（JSON）に書き、
   `cargo tools score` で合計と判定を出す
5. 1 位が**合格点以上**なら、1 位に決める（同じ点なら、重い分類の点が高い方）。合格点は**案出しの回によらず一律 80 点**
   （利用者が決めた。2026-10-17）。採点のファイルには `"rule": "2026-10-17"` を書く
6. 合格点に届かないときは決めない。低い項目と減点を見直し、**案出しからやり直す**（5 案以上。前の回で効いた所は持ち越してよいが、
   新しい案を 3 案以上入れる）。採点はまた別のエージェントが、撮り直した画像で付ける。3 回目でも届かなければ、いちばん高い案に決め、
   足りない点とその理由を利用者に伝える
7. 決めた案を作ったら、作る前と後を `shoot` で撮り、別のエージェントが同じ物差しで採点する（採点のファイルの `"built"`）。
   作った後も、合格点以上か、減点が残っていないかを確かめ、届かなければ直して撮り直す。比べた画像は比較のページ（Artifact）で見せる

**加点**（100 点満点。4 分類・11 項目を 0〜10 で付け、重みを掛けて足す）

| 分類 | 項目（重み） |
|---|---|
| わかりやすさ（32） | 順序（8: 目と手が使う順に流れる）・チャンク（8: まとまりが一目で分かれる）・階層化（8: 最初に見る物が 1 つ・主と従の差）・視覚化（8: 数・状態を形・色・位置で見せる） |
| 使いやすさ（30） | ステップ数（10: 目的までの手が少ない）・考えさせない（10: 探させない・思い出させない・推測させない）・直感的（10: 見た目どおりに動く・慣れた型） |
| 統一感（20） | 形と色（10: 同じ物は同じ形・同じ色）・言葉と置き場（10: 同じ物は同じ言葉・同じ場所） |
| 美しさ（18） | 整列・余白・釣り合い（9）・色と文字の調子（9: 色数・強弱・読みやすさ） |

**減点**（見つけた所ごとに引く。どの画像のどこで見たかを書く）: 機能が消える・届かない −10、見切れ・はみ出し −5、重なり −5、
想定外の折り返し（1 段のはずが 2 段・ボタンの字が折れる） −3、読みにくい字（11px 未満・コントラスト 4.5 未満の本文） −3、
要らないスクロール −3、状態が見えない −3、前より手が増える −2／手、色だけで区別 −2
