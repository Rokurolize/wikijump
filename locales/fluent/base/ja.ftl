### Base localization / generic strings
### Messages should only go into this file if they are widely used,
### or are particularly important to localize.

## Terms

-service-name = Wikijump

## Special

# Shows whenever a message is still being loaded
message-loading = 読み込み中…

# Shown when JavaScript is disabled in the browser.
noscript-notice = 完全な機能を利用するには JavaScript が必要で、折りたたみなどの一部のコンテンツは JavaScript なしでは動作しません。

# Shown after copying a forum post permalink.
forum-post-permalink-copied = フォーラム投稿のリンクをクリップボードにコピーしました。

goto-home = ホームページに移動

goto-service = { -service-name }に移動

base-title = { $title } | { -service-name }

navigated-to = { $path }に移動しました

## Generic

about = 概要

about-info = プラットフォーム情報
    .backend = バックエンド
    .frontend = フロントエンド
    .package-name = パッケージ名
    .package-description = パッケージの説明
    .package-license = パッケージのライセンス
    .package-repository = パッケージのリポジトリ
    .package-version = パッケージのバージョン
    .rustc-version = Rustc のバージョン
    .cargo-version = Cargo のバージョン
    .built-at = ビルド日時
    .git-commit = Git コミット
    .ftml-commit = FTML コミット
    .blurb = Wikijump は、共同創作とワールドビルディングのための無料のオープンソースプラットフォームです。Wikidot の後継として、Wikijump チームと SCP コミュニティによって開発されています。
    .blog = Wikijump ブログ
    .node-version = Node のバージョン
    .pnpm-version = pnpm のバージョン
account = アカウント
alt-title = 代替タイトル
applications = 参加申請
avatar = アバター
breadcrumbs = パンくずリスト
cancel = キャンセル
change = 変更
children = 子ページ
clear = クリア
close = 閉じる
confirm = 確認
dashboard = ダッシュボード
delete = 削除
docs = ドキュメント
download = ダウンロード
edit = 編集
editor = エディター
error = エラー
files = ファイル
footer = ページフッター
general = 一般
header = ページヘッダー
help = ヘルプ
history = 履歴
inbox = 受信トレイ
invitations = 招待
layout = レイアウト
load = 読み込み
main-content = メインコンテンツ
messages = メッセージ
move = 移動
navigation = ナビゲーション
notifications = 通知
options = オプション
parents = 親ページ
preview = プレビュー
privacy = プライバシー
profile = プロフィール
publish = 公開
restore = 復元
reveal-sidebar = サイドバーを表示
save = 保存
security = セキュリティ
send = 送信
sent = 送信済み
settings = 設定
share = 共有
  .copied = リンクをクリップボードにコピーしました。
  .failed = このリンクを共有できませんでした。
sidebar = サイドバー
tags = タグ
terminology = 用語
terms-conditions = 利用規約
title = タイトル
upload = アップロード
view = 表示
vote = 評価

search = 検索
  .placeholder = 検索…

## Generic Authentication

login = ログイン
  .toast = ログインしました。

logout = ログアウト
  .toast = ログアウトしました。

register = 登録
  .toast = 登録しました。
  .disabled-notice = このWikijumpではアカウントの新規作成を受け付けていません。アカウントは管理者が作成します。
  .legal-notice = アカウントを作成すると、
  .legal-terms = 利用規約
  .legal-conjunction = および
  .legal-privacy = プライバシーポリシー
  .legal-suffix = に同意したものとみなされます。
  .challenge = セキュリティチェック
  .challenge-instruction = 続行するには、この計算問題を解いてください:{ " " }
  .challenge-placeholder = 答えを入力してください...
  .challenge-reload = セキュリティチェックを再読み込み
  .failure-retry = 登録を完了できませんでした。新しいセキュリティチェックに答えて、もう一度お試しください。
  .passcode = 登録パスコード
  .passcode-info = 公開登録は無効です。アカウントを作成するには、有効な一時パスコードを入力してください。

specifier = メールアドレスまたはユーザー名
  .placeholder = メールアドレスまたはユーザー名を入力…

mfa-code = MFA コード

username = ユーザー名
  .placeholder = ユーザー名を入力…
  .info = ユーザー名は後から変更できます。

email = メールアドレス
  .placeholder = メールアドレスを入力…
  .info = メールアドレスは公開されません。

password = パスワード
  .placeholder = パスワードを入力…

confirm-password = パスワードの再入力

forgot-password = パスワードを忘れた場合
  .question = パスワードをお忘れですか？

reset-password = パスワードを再設定

remember-me = ログイン状態を保持

create-account = アカウントを作成

field-required = この項目は必須です。

characters-left = { $count ->
  [1] 残り1文字
  *[other] 残り{ $count }文字
}

hold-to-show-password = 長押しでパスワードを表示

## Errors

error-404 =
  .generic = リクエストされたリソースが見つかりませんでした。
  .page = リクエストされたページが見つかりませんでした。
  .user = リクエストされたユーザーが見つかりませんでした。

error-form =
  .missing-fields = 必須項目をすべて入力してください。
  .password-mismatch = パスワードが一致しません。
  .password-too-short = パスワードは15文字以上で入力してください。
  .email-invalid = メールアドレスの形式が正しくありません。

error-api =
  .GENERIC = リクエストの処理中に問題が発生しました。
  .INTERNAL = 内部サーバーエラーが発生しました。後でもう一度お試しください。
  .NO_CONNECTION = インターネットに接続されていません。
  .BAD_SYNTAX = サーバーがリクエストを理解できませんでした。
  .FORBIDDEN = この操作を行う権限がありません。
  .NOT_FOUND = リクエストされたリソースが見つかりませんでした。
  .CONFLICT = リクエストされたリソースは別のリソースと競合しています。

  .ACCOUNT_ALREADY_VERIFIED = このアカウントはすでに確認済みです。
  .ACCOUNT_NO_EMAIL = このアカウントにはメールアドレスがありません。
  .ALREADY_LOGGED_IN = すでにログインしています。
  .FAILED_TO_UPDATE_PROFILE = プロフィールを更新できませんでした。
  .INVALID_AVATAR = アップロードされたファイルは有効な画像ではありません。
  .INVALID_EMAIL = メールアドレスが無効です。
  .INVALID_LANGUAGE_CODE = 言語コードが無効です。
  .INVALID_PASSWORD = パスワードが無効です。
  .INVALID_SESSION = セッションの有効期限が切れました。再度ログインしてください。
  .INVALID_SPECIFIER = メールアドレスまたはユーザー名が無効です。
  .INVALID_USERNAME = ユーザー名が無効です。
  .LOGIN_FAILED = ログインに失敗しました。認証情報を確認してください。
  .NOT_LOGGED_IN = ログインしていません。
  .UNKNOWN_EMAIL = そのメールアドレスのアカウントはありません。
  .UNKNOWN_USER = そのユーザー名のアカウントはありません。
  .WRONG_PASSWORD = パスワードが正しくありません。

error-418 = 私はティーポットです
### Editor UI (ED-9)

editor-toolbar-label = Wikiテキスト編集ツールバー
editor-toolbar-note = ソース編集：ボタンはWikidotのソースを挿入または囲みます。WYSIWYG出力は作成せず、テキストソースが常に優先されます。ショートカット：Ctrl/Cmd+B 太字、Ctrl/Cmd+I 斜体、Ctrl/Cmd+K リンク。他のショートカットはボタンのツールチップにあります。
editor-filter-override = この保存でコンテンツフィルターを上書き
editor-filter-override-hint = 保存がコンテンツフィルターによって拒否されました。このサイトのフィルター処理を上書きする権限がある場合にのみ使用してください。上書きは監査ログに記録されます。
editor-content-flag-warning = 保存しました。このコンテンツはモデレーターのレビュー対象に登録されました。
editor-wikitext-save-guard-title = Wikitext の構文警告
editor-wikitext-save-guard-jump = 該当箇所へ戻る
editor-wikitext-save-guard-save-anyway = 警告を承知で保存
editor-toolbar-heading1 = 見出しレベル 1
editor-toolbar-heading2 = 見出しレベル 2
editor-toolbar-heading3 = 見出しレベル 3
editor-toolbar-heading4 = 見出しレベル 4
editor-toolbar-heading5 = 見出しレベル 5
editor-toolbar-heading6 = 見出しレベル 6
editor-toolbar-bold = 太字
editor-toolbar-italic = 斜体
editor-toolbar-strike = 打ち消し線
editor-toolbar-teletype = 等幅文字
editor-toolbar-quote = 引用ブロック
editor-toolbar-bulleted-list = 箇条書きリスト
editor-toolbar-numbered-list = 番号付きリスト
editor-toolbar-horizontal-rule = 水平線
editor-toolbar-raw = 生テキスト
editor-toolbar-link = リンクを挿入
editor-toolbar-image = 画像を挿入
editor-toolbar-table = 表のひな形を挿入
editor-toolbar-code = コードブロック
editor-toolbar-footnote = 脚注
editor-toolbar-math = 数式ブロック
editor-toolbar-inline-math = 行内数式
editor-hint-notice = エディターのヒューリスティック警告：{ $count } 件 — レンダリングエラーではありません。
editor-link-prompt = リンク先
editor-image-prompt = 画像のURL
editor-preview-current = プレビューは最新です。
editor-preview-stale = プレビューは古くなっています。最新の編集のレンダリングを待っています。
editor-preview-loading = プレビューをレンダリング中…
editor-preview-paused = プレビューを一時停止中。変更はレンダリングされていません。
editor-preview-error = プレビューに失敗しました。編集と保存は引き続き利用できます。
editor-preview-timeout = プレビューのレンダリングがタイムアウトしました。
editor-preview-failed = プレビューに失敗しました。
editor-preview-failure = プレビューのレンダリングに失敗しました：{ $message }
editor-preview-pause = プレビューを一時停止
editor-preview-resume = プレビューを再開
editor-preview-retry = プレビューを再試行
editor-back-to-source = ソースに戻る
editor-properties-heading = ページのプロパティ
editor-properties-title = タイトル
editor-properties-alt-title = 別タイトル
editor-properties-layout = レイアウト
editor-properties-default-layout = デフォルト
editor-properties-layout-hint = レイアウトはページの「オプション」メニューから変更してください。
editor-properties-theme = ページテーマ
editor-properties-theme-description = このページだけにテーマを設定します。ページ本文やページツリー移動とは別に保存されます。
editor-properties-theme-source = テーマの種類
editor-properties-theme-inherit = カテゴリーのテーマを継承
editor-properties-theme-built-in = ビルトイン
editor-properties-theme-external = 外部 HTTPS
editor-properties-theme-custom = カスタム CSS
editor-properties-theme-built-in-id = ビルトイン・テーマ ID
editor-properties-theme-external-url = テーマ URL
editor-properties-theme-custom-css = CSS
editor-properties-theme-save = テーマを保存
editor-properties-theme-saving = ページテーマを保存しています…
editor-properties-theme-success = ページテーマを保存しました。
editor-properties-theme-failure = ページテーマを保存できませんでした。編集中の本文は変更されていません。
editor-properties-template = 初期テンプレート
editor-properties-no-template = テンプレートなし
editor-properties-tags = タグ
editor-properties-comments = リビジョンコメント
editor-properties-parent-heading = ページツリーの移動（親ページ）
editor-properties-parent-description = 親ページの変更はメタデータ編集ではなく、ページツリー構造の移動です。本文の保存後に適用され、独自のリビジョンを作成し、このページの編集権限が必要です。
editor-properties-parent-denied = このページをページツリー内で移動する権限がありません。親ページを変更する前に、サイト管理者に編集権限を依頼してください。
editor-properties-parent-load-error = 現在の親ページを読み込めませんでした。エディターを再読み込みして再試行してください。
editor-properties-parent = 親ページ
editor-properties-parent-hint-create = ページ作成時に適用されます。複数の親ページはスペースで区切ってください。
editor-properties-parent-hint-existing = 現在の親ページ：{ $parents }。フィールドを空にするとすべての親ページが削除されます。複数の親ページはスペースで区切ってください。
editor-properties-no-parents = なし
editor-properties-retry-move = ページツリーの移動を再試行
editor-section-heading = セクションを編集
editor-create-heading = 作成
editor-edit-heading = 編集
editor-checking-permission = 編集権限を確認中…
editor-acquiring-lock = ページの編集ロックを取得中…
editor-lock-conflict = このページは別のユーザーが編集中です。
editor-lock-superseded = 編集ロックが別のユーザーに取得されました。ロックを取り戻すまで保存は拒否されます。
editor-take-lock-back = ロックを取り戻す
editor-lock-status = このページはロックされています。
editor-lock-status-reason = 理由: { $reason }
editor-lock-status-editable = このロックに関係なく、このページを編集する権限があります。
editor-lock-reason-none = 理由なし
editor-lock-denied-title = ページがロックされています
editor-lock-denied-lead-in = ご注意ください:
editor-lock-denied-message = このページはロックされているため編集できません。理由: { $reason }
editor-draft-sync-error = ページの下書きが同期されていません：{ $message }
editor-draft-check-error = ページの下書きを確認できませんでした。
editor-draft-sync-failure = ページの下書きを同期できませんでした。
editor-draft-discard-failure = ページの下書きを破棄できませんでした。
editor-check-properties = ページのプロパティを確認してください。
editor-save-content-and-parent = ページの本文を保存し、ページツリーの移動を適用しています…
editor-save-properties = ページのプロパティを保存しています…
editor-save-parent = 本文を保存しました。ページツリーの移動を適用しています…
editor-save-parent-apply = ページツリーの移動を適用しています…
editor-parent-move-failure = ページツリーの移動リクエストが失敗しました。親ページを確認して再度お試しください。
editor-save-parent-success = ページのプロパティとページツリーの移動を保存しました。
editor-lock-request-failure = 編集ロックのリクエストが失敗しました。
editor-draft-title = 保存された下書きがあります
editor-draft-description = このページの下書きがあります。リビジョンとしては公開されておらず、現在のページ本文はエディターに残っています。
editor-draft-title-label = 下書きのタイトル：
editor-draft-choice = 下書きをエディターに復元するか、破棄できます。選択するまで下書きは変更されません。
editor-draft-restore = 下書きを復元
editor-draft-discard = 下書きを破棄
editor-draft-restored = 下書きをエディターに復元しました。
editor-draft-discarded = 下書きを破棄しました。
editor-save-result = ページを保存しました。
editor-save-partial = 本文は保存されましたが、ページツリーの移動は適用されませんでした。
editor-lease-title-conflict = ページが編集中です
editor-lease-title-changed = ページが変更されました
editor-lease-title-taken = 編集ロックが他のユーザーに取得されました
editor-lease-conflict-description = このページは現在別のユーザーが編集中のようです。詳細は次のとおりです：
editor-lease-conflict-user = ユーザー { $user } — ロックモード：{ $mode } — 残り時間：{ $remaining }
editor-lease-conflict-choice = ロックの期限切れを待つか、強制的に編集してロックを引き継ぐことができます。後者の場合、他の編集者は保存できなくなります。
editor-lease-changed-description = 編集開始後にページが変更されたため、保存は拒否されました。入力内容は現在のバージョンとマージされていません。
editor-lease-changed-choice = 現在のページを表示する、現在の本文でエディターを再読み込みする（変更内容は失われます）、または退出前に入力内容をコピーできます。
editor-lease-taken-description = 別の編集者がページの編集ロックを取得したため、保存は拒否されました。ロックを取り戻すと現在のバージョンに対して編集セッションが再開されます。またはエディターを退出できます。
editor-lease-edit-anyway = 強制的に編集
editor-lease-cancel = キャンセル
editor-lease-view-page = 現在のページを表示
editor-lease-reload = エディターを再読み込み
editor-lease-copy-text = 入力内容をコピー
editor-lease-close = 閉じる
editor-lease-leave = エディターを退出
editor-lease-dialog-title = ページの編集ロック

### Account settings entry points

account-settings =
    .heading = アカウントのセキュリティ
    .email-verified = メールアドレスは確認済みです。
    .email-not-verified = メールアドレスは未確認です。
    .password-reset-note = パスワードを忘れた場合は、パスワード再設定用のリンクを要求できます。
    .contacts-note = 連絡先と連絡先リクエストを管理します。
    .delete-account = アカウントの削除
    .delete-account-warning = アカウントの削除は取り消せません。あなたのウィキは引き続き運営されます。確認リンクをアカウントのメールアドレス宛に送信します。リンクを開き、パスワードで確認してください。

### Contacts

contacts = 連絡先
    .list = 連絡先
    .list-empty = 連絡先はまだありません。
    .incoming = 受信リクエスト
    .incoming-empty = 受信した連絡先リクエストはありません。
    .outgoing = 送信リクエスト
    .outgoing-empty = 送信した連絡先リクエストはありません。
    .accept = 承認
    .decline = 拒否
    .cancel = リクエストを取り消す
    .remove = 削除
    .add = 連絡先に追加
    .request-sent = 連絡先リクエストを送信しました
    .request-received = 連絡先リクエストを受信しました
    .existing = 連絡先に登録済みです
    .imported-unavailable = このユーザーにはローカルアカウントがないため、連絡先を利用できません。
    .error = 連絡先の操作を完了できませんでした。

### Private messages

private-messages =
    .compose = メッセージを作成
    .drafts = 下書き
    .edit-draft = 下書きを編集
    .reply = 返信
    .recipients = 宛先
    .recipients-help = アカウントのユーザー名をカンマ区切りで入力してください。
    .subject = 件名
    .body = メッセージ
    .from = 差出人
    .to = 宛先
    .date = 日時
    .open = 開く
    .back = 戻る
    .unread = 未読
    .read = 既読
    .mark-unread = 未読にする
    .mark-read = 既読にする
    .page-size = 1ページのメッセージ数
    .apply = 適用
    .previous = 前へ
    .next = 次へ
    .inbox-empty = 受信したメッセージはありません。
    .sent-empty = 送信したメッセージはありません。
    .drafts-empty = 下書きはありません。
    .missing = このメッセージまたは下書きは利用できません。
    .error-recipients = 宛先を1人以上入力してください。
    .error-recipient-missing = 一部の宛先は利用できません。
    .error-recipient-blocked = このユーザーにブロックされています。
    .error-subject = 件名を入力してください。
    .error-body = 本文を入力してください。
    .error-send = メッセージを送信できませんでした。
    .error-send-rate-limited = 送信回数の上限に達しました。しばらくしてからもう一度お試しください。
    .desktop-notification-title = 新しいプライベートメッセージ
site-blocks =
    .heading = サイトメッセージのブロック
    .description = 公式メッセージや招待を受け取りたくないサイトをブロックします。サイトの公開コンテンツや、必須のアカウント・セキュリティメールには影響しません。
    .site-label = サイトスラッグ
    .site-help = ブロックするサイトのスラッグを入力してください。
    .block = サイトをブロック
    .unblock = ブロック解除
    .empty = ブロックしているサイトはありません。
    .blocked = サイトをブロックしました。
    .unblocked = サイトのブロックを解除しました。
    .error = サイトのブロックを更新できませんでした。
    .error-site = 有効なサイトスラッグを入力してください。
    .error-member = ブロックする前にサイトを退会してください。

user-display-preferences =
  .color-scheme = 配色
  .color-scheme-system = システムに従う
  .color-scheme-light = ライト
  .color-scheme-dark = ダーク
  .font = フォント
  .font-default = 既定
  .font-open-dyslexic = OpenDyslexic
  .font-open-dyslexic-note = このインストールには OpenDyslexic は同梱されていません。デバイスにインストールされている場合はそれを使用し、ない場合は幅の広いシステムのサンセリフ代替フォントを適用します。
  .no-redirect = リダイレクトを追跡しない
  .no-redirect-note = Redirect モジュールを含むページでリダイレクトせずにそのページに留まります。すべての表示で /noredirect/true を指定した場合と同じ動作です。ページで明示的に /noredirect を指定した場合は、その表示ではそちらが優先されます。
  .desktop-notifications = デスクトップ通知
  .desktop-notifications-note = サイトを閲覧中に新しいプライベートメッセージが届いたときに、ブラウザのデスクトップ通知を表示します。ページ内のトーストとは別の機能です。有効にすると、ブラウザが通知の許可を求めます。
  .desktop-notifications-denied = ブラウザでデスクトップ通知がブロックされています。使用するには、ブラウザの設定でこのサイトの通知を許可してから、もう一度オンにしてください。

chrome-locale-switcher =
  .label = 表示言語
  .switch = 言語を切り替える

user-content-warning-settings = コンテンツ警告
  .note = この非公開リストのタグは自分の閲覧だけに適用されます。警告対象のページには通知を表示し、非表示対象のページは自分が見る一覧から除きます。
  .tag = タグ
  .mode = モード
  .warn = 警告
  .hide = 非表示
  .add = タグを保存
  .remove = 削除
  .empty = 保存済みのコンテンツ警告タグはありません。
user-display-locale-order =
  .label = 言語の順序
  .primary = プライマリ
  .fallback = フォールバック { $index }
  .move-up = { $locale } を上へ移動
  .move-down = { $locale } を下へ移動
  .remove = { $locale } を削除
  .add-label = 表示言語を追加
  .choose-language = 言語を選択
  .add = 追加
error-http =
  .not-found-title = 見つかりません
  .not-found-message = 要求されたリソースは見つかりませんでした。
  .forbidden-title = アクセス拒否
  .forbidden-message = このリソースにアクセスする権限がありません。
  .internal-title = 内部エラー
  .internal-message = リクエストの処理中に問題が発生しました。
  .request-title = リクエストエラー
  .request-message = リクエストを完了できませんでした。
