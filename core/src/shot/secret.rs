//! 人に見せる前に隠した方がよさそうな所を、読み取った字から見つける（モザイクの候補）。
//!
//! 見つける物: メールアドレス・電話番号・郵便番号・カード番号・マイナンバー・「パスワード:」などの後ろの字。
//! 決めるのは人なので、見落とさない方へ寄せる。ただし日付・金額・版のように、よく出て隠さない物は候補にしない。
//! 字の読み違い（全角・長音とハイフン・@ の形違い）は、同じ字と見なしてから探す。

use super::text::Span;
use super::Area;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Mail,
    Phone,
    Postal,
    Card,
    MyNumber,
    Secret,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Mail => "メール",
            Kind::Phone => "電話番号",
            Kind::Postal => "郵便番号",
            Kind::Card => "カード番号",
            Kind::MyNumber => "マイナンバー",
            Kind::Secret => "パスワードなど",
        }
    }
}

/// 隠す候補 1 つ。
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub kind: Kind,
    pub text: String,
    pub area: Area,
}

/// 後ろに書いてある物を隠す見出し（小文字で比べる）。
const HEADS: [&str; 8] = ["パスワード", "password", "passwd", "暗証番号", "pin", "口座番号", "ログインid", "apiキー"];

/// 比べるための字にそろえる（全角の英数字・記号は半角に。ハイフンに見える字は「-」に）。
fn plain(c: char) -> char {
    match c {
        '\u{ff01}'..='\u{ff5e}' => plain(char::from_u32(c as u32 - 0xfee0).unwrap_or(c)),
        'ー' | '―' | '‐' | '–' | '—' | '−' | '一' => '-',
        '©' | '®' => '@',
        '\u{3000}' => ' ',
        '。' => '.',
        c => c,
    }
}

/// 続けて読めるまとまりの中の、隠した方がよさそうな所。
/// wide: 画像の幅。右の縁で切れたまとまりは、途中までの番号・メールも拾う（書き写せる所まで写っているため）。
pub fn find(rows: &[Vec<Span>], wide: i32) -> Vec<Found> {
    let mut out = vec![];
    for row in rows {
        for (i, s) in row.iter().enumerate() {
            let c: Vec<char> = s.text.chars().map(plain).collect();
            let mut hits = mails(&c);
            hits.extend(numbers(&c));
            hits.extend(after_head(&c));
            if s.area.x + s.area.w + s.area.h >= wide {
                hits.extend(cut_off(&c));
            }
            // 見出しだけのまとまり（表の「パスワード」の右のセル）は、右隣を隠す
            if hits.is_empty() && HEADS.iter().any(|h| head_text(&h.chars().map(plain).collect::<Vec<_>>()) == head_text(&c)) {
                if let Some(next) = row.get(i + 1) {
                    out.push(Found { kind: Kind::Secret, text: next.text.clone(), area: next.area });
                }
            }
            // 重なった物は、先に見つけた（確かな）方だけ
            let mut used: Vec<(usize, usize)> = vec![];
            let mut kept = vec![];
            for (kind, a, b) in hits {
                if used.iter().all(|&(x, y)| b <= x || a >= y) {
                    used.push((a, b));
                    kept.push((a, b, kind));
                }
            }
            kept.sort_by_key(|k| k.0);
            out.extend(kept.into_iter().map(|(a, b, kind)| Found {
                kind,
                text: s.text.chars().skip(a).take(b - a).collect(),
                area: s.cover(a, b - a),
            }));
        }
    }
    out.dedup();
    out
}

type Hit = (Kind, usize, usize);

fn head_text(c: &[char]) -> String {
    c.iter().filter(|c| !c.is_whitespace() && !matches!(c, ':' | '-')).collect::<String>().to_lowercase()
}

fn mails(c: &[char]) -> Vec<Hit> {
    let user = |x: char| x.is_ascii_alphanumeric() || "._%+-".contains(x);
    let host = |x: char| x.is_ascii_alphanumeric() || ".-".contains(x);
    let mut out = vec![];
    for at in (0..c.len()).filter(|&i| c[i] == '@') {
        // 読み取りが「. 」「@ 」と空けることがあるので、記号の隣の空白 1 つは続きと見る
        let glue = |i: usize| c[i] == ' ' && (i == at + 1 || i + 1 == at || c[i - 1] == '.' || c.get(i + 1) == Some(&'.'));
        let mut a = at;
        while a > 0 && (user(c[a - 1]) || (a > 1 && glue(a - 1) && user(c[a - 2]))) {
            a -= 1;
        }
        let mut b = at + 1;
        while b < c.len() && (host(c[b]) || (b + 1 < c.len() && glue(b) && host(c[b + 1]))) {
            b += 1;
        }
        while b > at + 1 && !c[b - 1].is_ascii_alphanumeric() {
            b -= 1;
        }
        if a < at && c[at + 1..b].contains(&'.') {
            out.push((Kind::Mail, a, b));
        }
    }
    out
}

/// 右の縁で切れた、途中までの電話番号・メール（まとまりの終わりまで続く物だけ）。
fn cut_off(c: &[char]) -> Option<Hit> {
    let n = c.len();
    let mail = c.iter().rposition(|x| *x == '@').and_then(|at| {
        let user = c[..at].iter().rev().take_while(|x| x.is_ascii_alphanumeric() || "._%+-".contains(**x)).count();
        let host = c[at + 1..].iter().all(|x| x.is_ascii_alphanumeric() || ".-".contains(*x));
        (user > 0 && host).then_some((Kind::Mail, at - user, n))
    });
    mail.or_else(|| {
        let tail = c.iter().rev().take_while(|x| x.is_ascii_digit() || "-()".contains(**x)).count();
        let t = &c[n - tail..];
        let digits: Vec<char> = t.iter().copied().filter(char::is_ascii_digit).collect();
        let phone = (5..10).contains(&digits.len()) && digits[0] == '0' && digits[1] != '0' && t.contains(&'-');
        phone.then_some((Kind::Phone, n - tail, n))
    })
}

/// 数字の並び（間に「-」「(」「)」空白・「.」のどれか 1 つまで）を拾い、桁の数と形で見分ける。
fn numbers(c: &[char]) -> Vec<Hit> {
    let mut out = vec![];
    let mut i = 0;
    while i < c.len() {
        let start = i;
        if !(c[i].is_ascii_digit() || (c[i] == '+' && c.get(i + 1).is_some_and(char::is_ascii_digit))) {
            i += 1;
            continue;
        }
        let mut groups: Vec<String> = vec![String::new()];
        let mut end = i;
        let mut seps = String::new();
        i += usize::from(c[i] == '+');
        while i < c.len() {
            if c[i].is_ascii_digit() {
                groups.last_mut().expect("初めの 1 つがある").push(c[i]);
                i += 1;
                end = i;
            } else if "-() ".contains(c[i]) {
                let from = i;
                while i < c.len() && "-() ".contains(c[i]) {
                    i += 1;
                }
                if i - from > 2 || !c.get(i).is_some_and(char::is_ascii_digit) {
                    break;
                }
                seps.push(c[from..i].iter().copied().find(|x| *x != ' ').unwrap_or(' '));
                groups.push(String::new());
            } else {
                break;
            }
        }
        i = i.max(start + 1);
        let before = start.checked_sub(1).map_or(' ', |k| c[k]);
        let after = c.get(end).copied().unwrap_or(' ');
        // 英字・小数・金額の一部は、番号ではない
        if before.is_ascii_alphanumeric()
            || after.is_ascii_alphabetic()
            || ".,¥\\$".contains(before)
            || (",".contains(after) || after == '円')
        {
            continue;
        }
        let from = if start > 0 && c[start - 1] == '(' && seps.starts_with(')') { start - 1 } else { start };
        if let Some(kind) = number_kind(&groups, &seps, c[start] == '+', before) {
            out.push((kind, from, end));
        }
    }
    out
}

fn number_kind(groups: &[String], seps: &str, plus: bool, before: char) -> Option<Kind> {
    let all: Vec<u32> = groups.concat().chars().filter_map(|c| c.to_digit(10)).collect();
    let sizes: Vec<usize> = groups.iter().map(String::len).collect();
    let dashed = seps.contains('-') || seps.contains(')');
    match all.len() {
        // 区切りの無い数字だけなら、市外局番らしい始まり（0 の次が 0 でない）を求める
        10 | 11 if all[0] == 0 && all[1] != 0 && sizes.len() <= 4 && (dashed || sizes.len() == 1 || seps.contains(' ')) => {
            Some(Kind::Phone)
        }
        11 | 12 if plus => Some(Kind::Phone),
        7 if sizes == [3, 4] && (seps == "-" || before == '〒') => Some(Kind::Postal),
        7 if before == '〒' => Some(Kind::Postal),
        12 if (sizes == [12] || sizes == [4, 4, 4]) && my_number(&all) => Some(Kind::MyNumber),
        14..=16 if luhn(&all) => Some(Kind::Card),
        _ => None,
    }
}

/// カード番号の確かめ算（読み違い・別の番号を外す）。
fn luhn(d: &[u32]) -> bool {
    let sum: u32 = d.iter().rev().enumerate().map(|(i, &x)| if i % 2 == 1 { x * 2 / 10 + x * 2 % 10 } else { x }).sum();
    d[0] != 0 && sum.is_multiple_of(10)
}

/// マイナンバーの確かめ算。
fn my_number(d: &[u32]) -> bool {
    let sum: u32 = (1..=11u32).map(|n| d[11 - n as usize] * if n <= 6 { n + 1 } else { n - 5 }).sum();
    let want = if sum % 11 <= 1 { 0 } else { 11 - sum % 11 };
    want == d[11]
}

/// 「パスワード: xxxx」の xxxx（続く英数字・記号）。
fn after_head(c: &[char]) -> Vec<Hit> {
    let low: Vec<char> = c.iter().map(|c| c.to_ascii_lowercase()).collect();
    let mut out = vec![];
    for head in HEADS {
        // 長音をハイフンにそろえた字で比べる
        let h: Vec<char> = head.chars().map(plain).collect();
        for i in (0..low.len()).filter(|&i| low[i..].starts_with(&h)) {
            if i > 0 && low[i - 1].is_ascii_alphanumeric() && h[0].is_ascii() {
                continue; // 英単語の途中（shopping の pin など）
            }
            let mut a = i + h.len();
            let colon = |x: char| matches!(x, ':' | '=' | '】' | ']');
            let from = a;
            while a < c.len() && (c[a] == ' ' || colon(c[a])) {
                a += 1;
            }
            if !c[from..a].iter().any(|x| colon(*x)) {
                continue; // 「パスワードを変更する」のような文
            }
            // 日本語の字に当たったら、次の項目（続けて読めると見てつながった所）
            let b = (a..c.len()).find(|&k| !c[k].is_ascii_graphic()).unwrap_or(c.len());
            if b > a {
                out.push((Kind::Secret, a, b));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::text::{spans, Word};
    use super::*;

    /// 評価関数のお手本: 文と、隠してほしい所。ふつうの文書・画面に出る形と、読み違いの形を混ぜる。
    const HIDE: [(&str, &[&str]); 22] = [
        ("お問い合わせは support@example.co.jp まで", &["support@example.co.jp"]),
        ("taro.yamada+a@example.com、hanako@mail.example.jp", &["taro.yamada+a@example.com", "hanako@mail.example.jp"]),
        ("メール info＠example。com", &["info＠example。com"]),
        ("To: yamada@ example. co.jp", &["yamada@ example. co.jp"]),
        ("TEL 03-1234-5678 / FAX 03-1234-5679", &["03-1234-5678", "03-1234-5679"]),
        ("携帯：０９０－１２３４－５６７８", &["０９０－１２３４－５６７８"]),
        ("電話(06)1234-5678", &["(06)1234-5678"]),
        ("0120ー123ー456", &["0120-123-456"]),
        ("+81 90-1234-5678", &["+81 90-1234-5678"]),
        ("09012345678", &["09012345678"]),
        ("〒100-0001 東京都千代田区", &["100-0001"]),
        ("〒1000001", &["1000001"]),
        ("カード番号 4111 1111 1111 1111 有効期限 12/28", &["4111 1111 1111 1111"]),
        ("5555-5555-5555-4444", &["5555-5555-5555-4444"]),
        ("個人番号 1234 5678 9018", &["1234 5678 9018"]),
        ("パスワード: Abc!2345", &["Abc!2345"]),
        ("Password：p@ss-word", &["p@ss-word"]),
        ("PIN: 4821", &["4821"]),
        ("口座番号：1234567", &["1234567"]),
        ("ログインID：yamada01 パスワード：hogehoge", &["yamada01", "hogehoge"]),
        ("担当 山田 090 1234 5678", &["090 1234 5678"]),
        ("暗証番号=0000", &["0000"]),
    ];
    /// 隠さなくてよい物（日付・金額・版・型番・ふつうの文）。
    const KEEP: [&str; 20] = [
        "2026-12-26 15:30:12",
        "2026年12月26日(土)",
        "合計 2,889,600円(税込)",
        "¥1,234,567",
        "バージョン 2.4.0 ビルド 26100.4652",
        "エラー コード 0x80070035",
        "192.168.10.24",
        "注文番号 A-20261226-0042",
        "パスワードを変更する",
        "パスワードを忘れた場合",
        "C:\\Users\\yamada\\Documents",
        "@yamada さん、確認お願いします",
        "shopping: 3 件",
        "1920×1080 125%",
        "数量 12 単価 148,000 金額 1,776,000",
        "請求書番号 20261226001",
        "進捗 100% (24/24)",
        "9:00-18:00",
        "JIS X 0208-1997",
        "50.0-60.5 mm",
    ];

    fn read(text: &str) -> Vec<Found> {
        // 読み取りが返す形（空白で切れた語）にして渡す
        let mut x = 0;
        let mut words = vec![];
        for w in text.split(' ') {
            let n = w.chars().map(|c| if c.is_ascii() { 10 } else { 20 }).sum::<i32>().max(1);
            words.push(Word { text: w.into(), area: Area { x, y: 0, w: n, h: 20 } });
            x += n + 8;
        }
        find(&spans(words), i32::MAX)
    }

    /// 評価関数: 見落とし 0・見つけ過ぎ 0（お手本の中で）。
    #[test]
    fn nothing_is_missed_and_common_text_is_left_alone() {
        let mut bad = vec![];
        for (text, want) in HIDE {
            let got: Vec<String> = read(text).into_iter().map(|f| f.text).collect();
            if got != want {
                bad.push(format!("{text} → {got:?}"));
            }
        }
        for text in KEEP {
            let got = read(text);
            if !got.is_empty() {
                bad.push(format!("隠さなくてよい: {text} → {got:?}"));
            }
        }
        assert!(bad.is_empty(), "{} 件\n{}", bad.len(), bad.join("\n"));
    }

    #[test]
    fn the_area_covers_only_the_found_letters() {
        let f = read("TEL 03-1234-5678 まで");
        assert_eq!(f.len(), 1);
        let a = f[0].area;
        assert!(a.x >= 36 && a.x <= 40 && (a.w - 120).abs() <= 2, "{a:?}");
    }

    /// 語の途中で切れるときは広めに隠す（「TEL:」と続けて 1 語に読まれた番号など。字の幅の見積もりがずれても漏らさない）。
    #[test]
    fn a_cut_inside_a_word_hides_a_little_more() {
        let w = Word { text: "TEL:03-1234-5678".into(), area: Area { x: 0, y: 0, w: 160, h: 20 } };
        let a = find(&spans(vec![w]), 9999)[0].area;
        assert_eq!((a.x, a.x + a.w), (30, 160));
    }

    /// 画像の右の縁で切れた番号・メールも隠す。縁でなければ、途中までの形は拾わない。
    #[test]
    fn a_number_cut_by_the_edge_is_hidden() {
        for (text, want) in [("佐藤 090-1234-56", "090-1234-56"), ("連絡先 s.sato@exam", "s.sato@exam")] {
            let words =
                text.split(' ').enumerate().map(|(i, t)| Word { text: t.into(), area: Area { x: i as i32 * 70, y: 0, w: 60, h: 20 } });
            let rows = spans(words.collect());
            assert_eq!(find(&rows, 135).iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), [want]);
            assert!(find(&rows, 500).is_empty());
        }
    }

    /// 表: 見出しのセルの右隣を隠す。
    #[test]
    fn the_cell_beside_a_heading_is_hidden() {
        let w = |x: i32, w: i32, t: &str| Word { text: t.into(), area: Area { x, y: 0, w, h: 20 } };
        let f = find(&spans(vec![w(0, 100, "パスワード"), w(200, 80, "abcd1234")]), 9999);
        assert_eq!(f.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), ["abcd1234"]);
    }
}
