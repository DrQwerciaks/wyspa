//! Finds the code to sign in or to confirm something with in what a
//! notification says ("Your verification code is 482 913"), for its
//! "Copy code" button. Nothing is looked up or sent: only the words count.

/// What a code is called, in the languages the app speaks and a few more.
const NAMES: &[&str] = &[
    "code", "passcode", "otp", "pin", "one-time password", "one time password", "usage unique",
    "código", "codigo", "codice", "contraseña de un solo uso", "senha de uso único",
    "einmalcode", "einmalpasswort", "bestätigungscode", "sicherheitscode", "verifizierungscode", "anmeldecode", "zugangscode",
    "kod", "kodu", "kodunuz", "kodem", "hasło jednorazowe", "şifreniz", "код", "кода", "кодом", "пароль",
    "mã", "कोड", "ओटीपी", "验证码", "校验码", "驗證碼", "動態密碼", "コード", "認証番号", "確認番号", "코드", "인증번호", "인증 번호",
];

/// Somewhere in a text about signing in or confirming.
const SIGNING_IN: &[&str] = &[
    "verif", "vérif", "authent", "otp", "one-time", "one time", "usage unique", "passcode", "2fa", "two-factor", "two-step", "factor", "facteur", "étapes",
    "confirm", "secur", "sécur", "sign in", "sign-in", "signing in", "log in", "log-in", "login", "connexion", "connecter", "identif",
    "segur", "iniciar sesión", "acceso", "acesso", "einmal", "bestätig", "sicherheit", "anmeld", "weryfik", "jednoraz", "bezpiecz", "logowan", "potwierd",
    "подтвер", "провер", "безопас", "вход", "doğrula", "güvenlik", "giriş", "xác minh", "xác thực", "xác nhận", "đăng nhập",
    "सत्याप", "सुरक्षा", "लॉगिन", "验证", "校验", "登录", "安全", "驗證", "登入", "認証", "確認", "ログイン", "セキュリティ", "인증", "확인", "로그인", "보안",
];

/// Right before a name, they make it another kind of code...
const OTHER_BEFORE: &[&str] = &[
    "promo", "promotion", "promotional", "discount", "coupon", "voucher", "gift", "referral", "zip", "postal", "post", "area", "country", "error", "exit", "status", "source",
    "qr", "bar", "tracking", "booking", "product", "dress", "クーポン", "エラー", "バー", "쿠폰", "할인", "오류", "바", "hata", "indirim", "posta", "vs", "vs.",
];

/// ...and so do these right after it.
const OTHER_AFTER: &[&str] = &[
    "promo", "postal", "de réduction", "de reduction", "de suivi", "d'erreur", "d’erreur", "de parrainage", "barre", "-barre", "qr", "cadeau", "source", "review", "de la route", "pénal", "civil",
    "de descuento", "de error", "de desconto", "de erro", "de rastreio", "de seguimiento", "de barras", "pocztowy", "rabatowy", "błędu", "ошибки", "скидк", "giảm giá", "đơn hàng", "vận đơn", "bưu",
];

/// The last digits of a card or a phone come after these.
const ENDING: &[&str] = &["ending in", "ending with", "ending", "ends in", "ends with", "terminant par", "finissant par", "se termine par", "terminada en", "que termina en", "final", "endet auf", "endend auf", "•", "*", "…", "..."];

/// Right after a number, these say that it is an amount or a time.
const UNITS: &[&str] = &["%", "€", "$", "£", "¥", "₹", "₽", "zł", "eur", "usd", "cad", "gbp", "pln", "dollar", "euro", "min", "sec", "hour", "heure", "jour", "day", "point", "km", "mb", "gb"];

/// How far from its name a code is looked for (characters): in a text about
/// signing in, and in any other.
const FAR: usize = 300;
const NEAR: usize = 30;

/// Something that looks like a code, from `at` to `end`.
#[derive(Debug, PartialEq)]
struct Found {
    at: usize,
    end: usize,
    code: String,
}

/// A letter or a digit that would belong to the same word. Scripts that put
/// no spaces between words don't count.
fn joins(c: char) -> bool {
    c.is_alphanumeric() && c < '\u{0900}'
}

fn gap(c: char) -> bool {
    matches!(c, ' ' | '\u{A0}' | '\u{202F}' | '-')
}

fn starts(t: &[char], at: usize, word: &str) -> bool {
    word.chars().enumerate().all(|(n, c)| t.get(at + n) == Some(&c))
}

/// Whether the text before `at` ends with the whole word `word`.
fn ends(t: &[char], at: usize, word: &str) -> bool {
    let n = word.chars().count();
    at >= n && starts(t, at - n, word) && !(at > n && joins(t[at - n - 1]) && t.get(at - n).is_some_and(|c| joins(*c)))
}

fn skip_spaces_back(t: &[char], mut at: usize) -> usize {
    while at > 0 && t[at - 1].is_whitespace() {
        at -= 1;
    }
    at
}

fn skip_spaces(t: &[char], mut at: usize) -> usize {
    while t.get(at).is_some_and(|c| c.is_whitespace()) {
        at += 1;
    }
    at
}

/// Where codes are named in `low`, the text in small letters.
fn names(low: &[char]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for at in 0..low.len() {
        for name in NAMES {
            let end = at + name.chars().count();
            let whole = !(at > 0 && joins(low[at - 1]) && joins(low[at])) && !(low.get(end).is_some_and(|c| joins(*c)) && joins(low[end.min(low.len()) - 1]));
            if !starts(low, at, name) || !whole {
                continue;
            }
            let (before, after) = (skip_spaces_back(low, at), skip_spaces(low, end));
            if !OTHER_BEFORE.iter().any(|w| ends(low, before, w)) && !OTHER_AFTER.iter().any(|w| starts(low, after, w)) {
                out.push((at, end));
            }
        }
    }
    out
}

/// Whether what is from `at` to `end` stands by itself: not a part of an
/// address, a date, a price, an order's number...
fn alone(t: &[char], low: &[char], at: usize, end: usize) -> bool {
    let (before, far_before) = (at.checked_sub(1).map(|i| t[i]), at.checked_sub(2).map(|i| t[i]));
    let (after, far_after) = (t.get(end).copied(), t.get(end + 1).copied());
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    if before.is_some_and(|c| joins(c) || "#+/=@_&?$€£¥₹₽".contains(c)) || after.is_some_and(|c| joins(c) || "/=@_&%€$£¥₹₽".contains(c)) {
        return false;
    }
    // "G-482913" is how Google writes its codes; "INV-482913" is no code.
    let google = far_before == Some('G') && !at.checked_sub(3).is_some_and(|i| joins(t[i]));
    if before == Some('-') && far_before.is_some_and(joins) && !google || after == Some('-') && far_after.is_some_and(joins) {
        return false;
    }
    if before.is_some_and(|c| ".,:'’".contains(c)) && digit(far_before) || after.is_some_and(|c| ".,:'’".contains(c)) && digit(far_after) {
        return false;
    }
    let word = t[..at].iter().rposition(|c| c.is_whitespace()).map_or(0, |i| i + 1);
    let address: String = low[word..at].iter().collect();
    if address.contains("//") || address.contains("www.") {
        return false;
    }
    let (left, right) = (skip_spaces_back(low, at), skip_spaces(low, end));
    if left > 0 && "$€£¥₹₽".contains(low[left - 1]) || ENDING.iter().any(|w| ends(low, left, w)) {
        return false;
    }
    // (on the same line: the next one says something else)
    low[end..right].contains(&'\n') || !UNITS.iter().any(|w| starts(low, right, w))
}

/// Everything in the text that looks like a code.
fn candidates(t: &[char], low: &[char]) -> Vec<Found> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < t.len() {
        let in_word = |c: char| c.is_ascii_digit() || c.is_ascii_uppercase();
        if !in_word(t[at]) {
            at += 1;
            continue;
        }
        let run = |from: usize| from + t[from..].iter().take_while(|c| in_word(**c)).count();
        let mut end = run(at);
        // In two halves: "482 913", "482-913", "X7K-9QP".
        if end - at == 3 && t.get(end).is_some_and(|c| gap(*c)) {
            let next = run(end + 1);
            let digits = t[at..end].iter().chain(&t[end + 1..next]).all(|c| c.is_ascii_digit());
            if next - end == 4 && (digits || t[end] == '-') {
                end = next;
            }
        }
        let halves = end - at == 7 && gap(t[at + 3]);
        let chars = || t[at..end].iter().filter(|c| c.is_ascii_alphanumeric());
        let (len, digits) = (chars().count(), chars().filter(|c| c.is_ascii_digit()).count());
        let sound = if digits == len { (4..=8).contains(&len) } else { digits > 0 && (5..=8).contains(&len) };
        // More digits beside it: a part of a phone's or a card's number.
        let more = |sep: Option<char>, c: Option<char>| sep.is_some_and(gap) && c.is_some_and(|c| c.is_ascii_digit());
        let of_more = digits == len && (halves || len == 4)
            && (more(at.checked_sub(1).map(|i| t[i]), at.checked_sub(2).map(|i| t[i])) || more(t.get(end).copied(), t.get(end + 1).copied()));
        if sound && !of_more && alone(t, low, at, end) {
            // Halves of digits are written apart only to be read.
            let code = if digits == len { chars().collect() } else { t[at..end].iter().collect() };
            out.push(Found { at, end, code });
        }
        at = end.max(at + 1);
    }
    out
}

/// The code in a notification, if it is there to give one.
pub fn find(title: &str, body: &str) -> Option<String> {
    let t: Vec<char> = title.chars().chain(['\n']).chain(body.chars()).collect();
    // One small letter for each, so that both have the same places.
    let low: Vec<char> = t.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let names = names(&low);
    if names.is_empty() {
        return None;
    }
    let text: String = low.iter().collect();
    let signing_in = SIGNING_IN.iter().any(|w| text.contains(w));
    let mut best: Option<(usize, String)> = None;
    for f in candidates(&t, &low) {
        // From the nearest name; one that comes after the code counts less.
        let Some(away) = names.iter().filter_map(|(at, end)| f.at.checked_sub(*end).or_else(|| at.checked_sub(f.end).map(|d| d + 10))).min() else { continue };
        let digits = f.code.chars().all(|c| c.is_ascii_digit());
        let year = digits && f.code.len() == 4 && (f.code.starts_with("19") || f.code.starts_with("20"));
        if away > if signing_in { FAR } else { NEAR } || !digits && !signing_in || year && away > 10 {
            continue;
        }
        // Most codes are six digits.
        let score = away + if digits && f.code.len() == 6 { 0 } else { 20 };
        if best.as_ref().is_none_or(|(s, _)| score < *s) {
            best = Some((score, f.code));
        }
    }
    best.map(|(_, code)| code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_found_however_they_are_said() {
        for (title, body, code) in [
            ("Google", "G-482913 is your Google verification code.", "482913"),
            ("Discord", "Your Discord verification code is: 482913", "482913"),
            ("Microsoft", "Code de sécurité\nUtilisez le code suivant pour le compte sa**9@outlook.com : 4829137", "4829137"),
            ("Banque", "482 913 est votre code de vérification. Il expire dans 10 minutes.", "482913"),
            ("WhatsApp", "Your WhatsApp code: 482-913", "482913"),
            ("Slack", "Slack confirmation code: X7K-9QP", "X7K-9QP"),
            ("Steam", "Your Steam account: sign in\nHere is the login code you need: R4T9K", "R4T9K"),
            ("Anna", "the door code is 4821", "4821"),
            ("Your code", "Hello Samy,\nsomeone is trying to sign in to your account from a new device. If this was you, enter this on the page: 482913", "482913"),
            ("Shop", "Your verification code is 2027", "2027"),
            ("Steuer", "Ihr Bestätigungscode lautet 48291", "48291"),
            ("Banco", "Tu código de verificación es 482913", "482913"),
            ("Bank", "Twój kod weryfikacyjny to 482913.", "482913"),
            ("Банк", "Код подтверждения: 4829", "4829"),
            ("Banka", "Doğrulama kodunuz 482913", "482913"),
            ("Ngân hàng", "Mã xác minh của bạn là 482913", "482913"),
            ("बैंक", "आपका सत्यापन कोड 482913 है", "482913"),
            ("银行", "您的验证码是482913，5分钟内有效", "482913"),
            ("LINE", "認証番号は482913です", "482913"),
            ("은행", "인증번호 [482913]를 입력하세요", "482913"),
        ] {
            assert_eq!(find(title, body).as_deref(), Some(code), "{title}: {body}");
        }
    }

    #[test]
    fn other_numbers_are_no_codes() {
        for (title, body) in [
            ("Shop", "Your order 482913 is confirmed"),
            ("Shop", "Use promo code 482913 to save, or confirm your order"),
            ("Boutique", "Code promo 48291 : -20 % dès la prochaine connexion"),
            ("Livraison", "Votre code de suivi 77881234"),
            ("Shop", "Use code SAVE20 for 20% off"),
            ("Mairie", "Code postal 75001"),
            ("Build", "Failed with error code 1603"),
            ("Anna", "Call me at 514 555 1234, the code is the same"),
            ("Bank", "Sign in with the code sent to the phone ending in 4821"),
            ("Bank", "Your code was used to pay $4821.50 on 2027-01-01 at 12:30"),
            ("Account", "We sent a security code. Open https://example.com/v/482913 to sign in"),
            ("Repo", "Code review on #4821"),
            ("News", "The best security talks of 2026, and the code behind them"),
            ("Timer", "Your login code lasts 1440 minutes"),
            ("Anna", "Lunch?"),
            ("", ""),
        ] {
            assert_eq!(find(title, body), None, "{title}: {body}");
        }
    }

    #[test]
    fn the_code_is_told_from_the_numbers_around_it() {
        assert_eq!(find("Bank", "Confirm the payment of $4821.00 on card 7731 from 12/31/2026 with code 905 112.").as_deref(), Some("905112"));
        assert_eq!(find("Shop", "Order 77120045. Your verification code: 482913. © 2027").as_deref(), Some("482913"));
    }
}
