//! 読み取った字の読み違いを、前後の字から**確実に分かる物だけ**直す。
//!
//! Windows の読み取りで、画面の字を測って（`ui/examples/ocr.rs`）決まって起きた違い: 形の似た漢字とカタカナ・番号の「-」・場所（パス）の「\」・
//! 数と住所の中の空き。文の意味を推し量る直しはしない（正しく読めた字を壊さない方を取る）。

use super::Area;

/// カタカナと形が同じに見える漢字など。
const ALIKE: [(char, char); 8] =
    [('工', 'エ'), ('力', 'カ'), ('口', 'ロ'), ('夕', 'タ'), ('卜', 'ト'), ('二', 'ニ'), ('八', 'ハ'), ('才', 'オ')];

fn is_kana(c: char) -> bool {
    ('ァ'..='ヺ').contains(&c) || c == 'ー'
}

fn is_kanji(c: char) -> bool {
    ('\u{3400}'..='\u{9fff}').contains(&c) || c == '々'
}

fn is_hira(c: char) -> bool {
    ('ぁ'..='ん').contains(&c)
}

/// 1 まとまりの字と、字ごとの場所。直すと字の数が変わることがあるので、一緒に動かす。
pub(super) fn tidy(text: &mut String, at: &mut Vec<Area>) {
    let mut t: Vec<char> = text.chars().collect();
    let was = t.clone();
    alike(&mut t);
    let mut gone = vec![false; t.len()];
    spaces(&t, &mut gone);
    path(&mut t, &mut gone);
    if t != was || gone.contains(&true) {
        *text = t.iter().zip(&gone).filter(|(_, g)| !**g).map(|(c, _)| *c).collect();
        let mut g = gone.iter();
        at.retain(|_| !g.next().copied().unwrap_or(false));
    }
}

/// 形の似た字を、隣の字に合わせる。
fn alike(t: &mut [char]) {
    for i in 0..t.len() {
        let (c, prev, next) = (t[i], i.checked_sub(1).map(|k| t[k]), t.get(i + 1).copied());
        let ahead: [char; 5] = std::array::from_fn(|k| t.get(i + k).copied().unwrap_or(' '));
        let after = |k: usize| ahead[k];
        t[i] = match c {
            // 番号・住所の区切り（A-2026・03-1234）
            'ー' | '一' | '―' | '－' if [prev, next].iter().all(|c| c.is_some_and(|c| c.is_ascii_alphanumeric())) => '-',
            // カタカナの続きの「一」は伸ばす音（「プラン一覧」「プラン一つ」は漢字のまま）
            '一' if prev.is_some_and(is_kana) && !next.is_some_and(|c| is_kanji(c) || is_hira(c) || c.is_ascii_digit()) => 'ー',
            // カタカナの前の漢字（「加工ライン」「3口タイプ」「二カ所」「口コミ」は漢字のまま）
            _ => match ALIKE.iter().find(|(k, _)| *k == c) {
                Some((_, kana))
                    if next.is_some_and(is_kana)
                        && !prev.is_some_and(|p| is_kanji(p) || p.is_numeric())
                        && !(matches!(c, '二' | '八') && matches!(after(1), 'カ' | 'ケ' | 'ヶ' | 'ヵ'))
                        && !(c == '口' && after(1) == 'コ' && after(2) == 'ミ') =>
                {
                    *kana
                }
                _ => c,
            },
        };
        // 「お間い合わせ」という言葉は無い
        if c == '間' && after(1) == 'い' && after(2) == '合' {
            t[i] = '問';
        }
        // 16 進の数の頭（0x80070035）
        if c == 'X' && prev == Some('0') && (1..=4).all(|k| after(k).is_ascii_hexdigit()) && (i < 2 || !t[i - 2].is_ascii_alphanumeric()) {
            t[i] = 'x';
        }
    }
}

/// 幅のそろった字体で、「,」「.」の後ろに空きがあるように見えた所をつなぐ（2, 889, 600・example. co. jp）。
fn spaces(t: &[char], gone: &mut [bool]) {
    let mut address = false; // 住所（@ や www を含む、空白で切れていない並び）の中か
    for i in 0..t.len() {
        if t[i] != ' ' {
            address |= t[i] == '@' || (t[i] == '/' && i > 0 && t[i - 1] == '/');
            continue;
        }
        let digits = t[i + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
        let thousand = i > 1 && t[i - 1] == ',' && t[i - 2].is_ascii_digit() && digits == 3;
        let dot = address && i > 0 && t[i - 1] == '.' && t.get(i + 1).is_some_and(|c| c.is_ascii_lowercase());
        gone[i] = thousand || dot;
        address &= dot;
    }
}

/// 場所（C:\Users\…）の「\」。日本語の字体では「¥」に見えるので、Y・¥・% と読まれる。
fn path(t: &mut [char], gone: &mut [bool]) {
    let mark = |c: char| matches!(c, 'Y' | '¥' | '￥' | '%' | '\\');
    let Some(start) = (0..t.len()).find(|&i| {
        let head = t[i].is_ascii_uppercase() && (i == 0 || !t[i - 1].is_ascii_alphanumeric());
        let skip = usize::from(t.get(i + 2) == Some(&' '));
        let (sep, first) = (t.get(i + 2 + skip).copied(), t.get(i + 3 + skip).copied());
        let name = first.is_some_and(|c| c.is_ascii_alphabetic());
        // 「C. Yamada」「C: Yes」と取り違えないよう、「.」と読まれた・空きがあるときは、大文字で始まる名前だけ
        let clear = t.get(i + 1) == Some(&':') && skip == 0;
        let colon = clear || (matches!(t.get(i + 1), Some(':' | '.')) && first.is_some_and(|c| c.is_ascii_uppercase()));
        head && colon && name && sep.is_some_and(mark)
    }) else {
        return;
    };
    t[start + 1] = ':';
    if t[start + 2] == ' ' {
        gone[start + 2] = true;
    }
    let mut prev = ':';
    for i in start + 2..t.len() {
        if gone[i] {
            continue;
        }
        // 大文字の Y は、小文字・数字・日本語のすぐ後ろにあるときだけ区切りと見る（名前の頭の Y は残る）
        let cut = t[i] == '¥' || t[i] == '￥' || t[i] == '%' || (t[i] == 'Y' && !prev.is_ascii_uppercase() && prev != '\\' && prev != ' ');
        if cut && i + 1 < t.len() {
            t[i] = '\\';
        }
        prev = t[i];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done(s: &str) -> String {
        let mut text = s.to_string();
        let mut at: Vec<Area> = (0..s.chars().count()).map(|i| Area { x: i as i32, y: 0, w: 1, h: 1 }).collect();
        tidy(&mut text, &mut at);
        assert_eq!(text.chars().count(), at.len(), "{s}: 字と場所の数が合わない");
        text
    }

    /// 測ったときに実際に返ってきた読み違い（見本の文の一部）。
    #[test]
    fn misreadings_seen_on_windows_are_mended() {
        for (got, want) in [
            ("サーバーに接続できません(工ラーコード0X80070035)", "サーバーに接続できません(エラーコード0x80070035)"),
            ("ご注文番号: Aー20261226-0042", "ご注文番号: A-20261226-0042"),
            ("合計2, 889, 600円", "合計2,889,600円"),
            ("s.sato@example. co. jpまたは03ー1234ー5678まで", "s.sato@example.co.jpまたは03-1234-5678まで"),
            ("C:YUsersYyamadaYDocumentsY手順書", "C:\\Users\\yamada\\Documents\\手順書"),
            ("C:%Users%yamada%DocumentsY手順書", "C:\\Users\\yamada\\Documents\\手順書"),
            ("C. YUsersYyamadaYDocumentsY手順書", "C:\\Users\\yamada\\Documents\\手順書"),
            ("お間い合わせは", "お問い合わせは"),
            ("メニュ一", "メニュー"),
        ] {
            assert_eq!(done(got), want);
        }
    }

    /// 評価関数: 正しい文は 1 字も変えない。
    #[test]
    fn right_text_is_left_alone() {
        for s in [
            "加工ラインの口コミ、二カ所と八カ月、3口タイプ",
            "プラン一覧とプラン一つ、オプション一式",
            "大工ノコギリ・入口ドア・火力アップ・5才アップ",
            "C. Yamada と Y. Tanaka、C: Yes / N: No",
            "D:\\Yamada\\2026\\Year.xlsx",
            "1, 2, 3 と 12, 34、10%引き、¥1,200",
            "Hello. world and more. see a.txt",
            "s@example.co.jp. See you",
            "間いた 時間 仲間 0X 80X24",
            "",
        ] {
            assert_eq!(done(s), s);
        }
    }
}
