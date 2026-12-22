//! アプリが、いま使っている表示言語を、状態として持つ。
//!
//! 画面へ返すエラーなど、「文にする所」が、ここを読む。コマンドごとに `lang` を受け取る形にはしない（設計書 ja-literals の決定）。
//!
//! 更新するのは、次の 2 か所だけ:
//! - 起動時（設定の言語を解決した直後。`auto` は OS の言語）
//! - 画面で言語を変えたとき（`set_menu_language`）
//!
//! CLI（`mrcr`・別プロセス）は、これを使わない。`--lang`・設定から、自分で言語を決める。

use crate::i18n::{Lang, SUPPORTED};
use std::sync::atomic::{AtomicUsize, Ordering};

/// 表示言語の入れ物。アプリには、グローバルな 1 つ（`CURRENT`）だけがあり、試験は、自分の入れ物を作って使う
/// （並行で走る他のテストが `get()` の値に頼るため、グローバルは書き換えない）。
pub struct Current(AtomicUsize);

impl Current {
    /// `SUPPORTED` の添字。0 は、既定の言語（`ja`）。
    pub const fn new() -> Self {
        Current(AtomicUsize::new(0))
    }

    pub fn set(&self, lang: Lang) {
        self.0.store(index_of(lang), Ordering::Relaxed);
    }

    pub fn get(&self) -> Lang {
        lang_at(self.0.load(Ordering::Relaxed))
    }
}

static CURRENT: Current = Current::new();

fn index_of(lang: Lang) -> usize {
    SUPPORTED.iter().position(|(_, l)| *l == lang).unwrap_or(0)
}

fn lang_at(index: usize) -> Lang {
    SUPPORTED.get(index).map(|(_, l)| *l).unwrap_or_default()
}

pub fn set(lang: Lang) {
    CURRENT.set(lang);
}

pub fn get() -> Lang {
    CURRENT.get()
}

/// 失敗を、いまの表示言語で文にする関数を、2 つずつ作る。`名前` はアプリの言語（`CURRENT`）で、`名前_with` は渡した入れ物で
/// （試験用。どちらも、同じ 1 行 `e.message(cur.get())` を通る）。
macro_rules! converters {
    ($($(#[$m:meta])* $name:ident, $with:ident: $ty:ty;)*) => {
        $(
            $(#[$m])*
            pub fn $name(e: $ty) -> String {
                $with(&CURRENT, e)
            }

            #[cfg_attr(not(test), allow(dead_code))]
            fn $with(cur: &Current, e: $ty) -> String {
                e.message(cur.get())
            }
        )*
    };
}

converters! {
    /// 履歴（`store.rs`）の失敗を、アプリのいまの表示言語で文にする（画面へ返す境目で使う）。
    store_error, store_error_with: mrcr_core::store::StoreError;
    /// フックの設定・インストールの失敗を、アプリのいまの表示言語で文にする。
    hook_error, hook_error_with: mrcr_core::hooks::HookError;
    /// 信頼の記録の失敗を、アプリのいまの表示言語で文にする。
    trust_error, trust_error_with: mrcr_core::trust::TrustError;
    /// 設計書フォルダの設定の失敗を、アプリのいまの表示言語で文にする。
    spec_folder_error, spec_folder_error_with: mrcr_core::spec_folder::SpecFolderError;
    /// API キーの保管の失敗を、アプリのいまの表示言語で文にする。
    keychain_error, keychain_error_with: crate::keychain::KeychainError;
    /// 履歴の集計・削除の失敗を、アプリのいまの表示言語で文にする。
    repodata_error, repodata_error_with: crate::repodata::RepoDataError;
    /// LLM 設定の失敗を、アプリのいまの表示言語で文にする。
    byok_error, byok_error_with: mrcr_core::byok::ByokError;
    /// メモ・対応済みの印の失敗を、アプリのいまの表示言語で文にする。
    notes_error, notes_error_with: mrcr_core::notes::NotesError;
    /// エージェントの報告の失敗を、アプリのいまの表示言語で文にする。
    agent_report_error, agent_report_error_with: mrcr_core::agent_report::AgentReportError;
}

/// スナップショットの失敗を、アプリのいまの表示言語で文にする（画面へ返す境目で使う）。大きさの上限には、変え方を足す。
pub fn snapshot_error(e: mrcr_core::snapshot::SnapshotError) -> String {
    snapshot_error_with(&CURRENT, e)
}

#[cfg_attr(not(test), allow(dead_code))]
fn snapshot_error_with(cur: &Current, e: mrcr_core::snapshot::SnapshotError) -> String {
    let m = e.message(cur.get());
    match e {
        mrcr_core::snapshot::SnapshotError::FileTooBig { .. } => m + cur.get().texts().exclude.hint_file_app,
        _ => m,
    }
}

/// 基準の文書の失敗を、アプリのいまの表示言語で文にする。文字数の上限には、変え方を足す。
pub fn spec_error(e: mrcr_core::spec::SpecError) -> String {
    spec_error_with(&CURRENT, e)
}

#[cfg_attr(not(test), allow(dead_code))]
fn spec_error_with(cur: &Current, e: mrcr_core::spec::SpecError) -> String {
    let m = e.message(cur.get());
    if e.is_length_limit() { format!("{m} {}", cur.get().texts().spec.hint_app) } else { m }
}

/// スナップショットの失敗を、枠の文に入れて文にする（枠も、いまの表示言語で組み立てる）。
pub fn snapshot_framed(e: mrcr_core::snapshot::SnapshotError, frame: mrcr_core::snapshot::Frame) -> String {
    snapshot_framed_with(&CURRENT, e, frame)
}

#[cfg_attr(not(test), allow(dead_code))]
fn snapshot_framed_with(cur: &Current, e: mrcr_core::snapshot::SnapshotError, frame: mrcr_core::snapshot::Frame) -> String {
    e.framed(cur.get(), frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 注意: 並行で走る他のテストが、`get()` の値に頼ることがある。ここでは、グローバルの値を書き換えない。

    #[test]
    fn every_supported_language_round_trips_through_its_index() {
        for (_, lang) in SUPPORTED {
            assert_eq!(lang_at(index_of(*lang)), *lang);
        }
    }

    #[test]
    fn the_initial_state_is_the_default_language_and_an_unknown_index_falls_back_to_it() {
        assert_eq!(lang_at(0), Lang::default());
        assert_eq!(lang_at(usize::MAX), Lang::default());
    }

    #[test]
    fn only_the_oversize_file_error_names_the_setting_in_both_languages() {
        use mrcr_core::snapshot::SnapshotError;
        for (code, lang) in SUPPORTED {
            let cur = Current::new();
            cur.set(*lang);
            let hint = lang.texts().exclude.hint_file_app;
            assert!(snapshot_error_with(&cur, SnapshotError::FileTooBig { bytes: 2, max: 1 }).ends_with(hint), "{code}");
            assert!(!snapshot_error_with(&cur, SnapshotError::GitSpawn { cause: "x".into() }).contains(hint), "{code}");
        }
    }

    #[test]
    fn the_default_language_is_the_first_supported_one() {
        assert_eq!(SUPPORTED[0].1, Lang::default());
    }

    fn has_japanese(s: &str) -> bool {
        s.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c))
    }

    /// 入れ物に言語を入れると、`get` がそれを返し、全部の変換が、その言語で文にする（グローバルは書き換えない）。
    #[test]
    fn every_converter_follows_the_language_set_in_its_holder() {
        use mrcr_core::{agent_report::AgentReportError, byok::ByokError, hooks::HookError, notes::NotesError, snapshot::{Frame, SnapshotError}, spec::SpecError, store::StoreError, trust::TrustError};
        use crate::{keychain::KeychainError, repodata::RepoDataError};
        let cur = Current::new();
        assert_eq!(cur.get(), Lang::Ja, "初期値は日本語");
        let all = |cur: &Current| -> Vec<String> {
            vec![
                snapshot_error_with(cur, SnapshotError::GitSpawn { cause: "x".into() }),
                snapshot_framed_with(cur, SnapshotError::GitSpawn { cause: "x".into() }, Frame::OpenRepo),
                store_error_with(cur, StoreError::SeqTooBig),
                hook_error_with(cur, HookError::NoRecipes),
                trust_error_with(cur, TrustError::Serialize { cause: "x".into() }),
                spec_error_with(cur, SpecError::Empty),
                spec_folder_error_with(cur, mrcr_core::spec_folder::SpecFolderError::NotDirectory { path: "x".into() }),
                keychain_error_with(cur, KeychainError::Empty),
                repodata_error_with(cur, RepoDataError::ReadHistory { cause: "x".into() }),
                byok_error_with(cur, ByokError::ModelLen),
                notes_error_with(cur, NotesError::OnlyFix),
                agent_report_error_with(cur, AgentReportError::Save { cause: "x".into() }),
            ]
        };
        let ja = all(&cur);
        assert_eq!(ja.len(), 12);
        assert!(ja.iter().all(|m| has_japanese(m)), "日本語: {ja:?}");
        cur.set(Lang::En);
        assert_eq!(cur.get(), Lang::En);
        let en = all(&cur);
        assert!(en.iter().all(|m| !has_japanese(m)), "英語に日本語: {en:?}");
        assert!(en.iter().zip(&ja).all(|(e, j)| e != j));
        cur.set(Lang::Ja);
        assert_eq!(all(&cur), ja, "日本語へ戻すと、元の文に戻る");
    }

    #[test]
    fn two_holders_do_not_affect_each_other_and_the_global_is_a_separate_one() {
        let (a, b) = (Current::new(), Current::new());
        a.set(Lang::En);
        assert_eq!((a.get(), b.get()), (Lang::En, Lang::Ja));
    }
}
