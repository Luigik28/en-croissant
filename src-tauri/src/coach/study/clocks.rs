//! Tempi sull'orologio dai commenti `[%clk h:mm:ss]` della partita (logica pura, testabile).

/// Secondi da "h:mm:ss", "m:ss" o "h:mm:ss.d".
fn parse_clock(text: &str) -> Option<f64> {
    let mut total = 0.0;
    for part in text.trim().split(':') {
        total = total * 60.0 + part.parse::<f64>().ok()?;
    }
    Some(total)
}

/// Il valore di `[%clk ...]` in un commento, se c'è.
fn clock_in_comment(comment: &str) -> Option<f64> {
    let i = comment.find("[%clk")?;
    let rest = &comment[i + "[%clk".len()..];
    let end = rest.find(']')?;
    parse_clock(&rest[..end])
}

/// Tempo rimasto dopo ogni mossa della linea principale: l'elemento k è dopo la mossa k+1.
/// Ignora varianti, numeri di mossa, simboli ($n, !, ?) e risultato.
pub fn mainline_clocks(movetext: &str) -> Vec<Option<f64>> {
    let mut clocks: Vec<Option<f64>> = Vec::new();
    let mut depth = 0usize;
    let mut chars = movetext.chars().peekable();
    let mut token = String::new();

    let flush = |token: &mut String, clocks: &mut Vec<Option<f64>>, depth: usize| {
        let t = token.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
        let is_move = !t.is_empty()
            && !t.starts_with('$')
            && !matches!(t, "1-0" | "0-1" | "1/2-1/2" | "*")
            && t.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
        if depth == 0 && is_move {
            clocks.push(None);
        }
        token.clear();
    };

    while let Some(c) = chars.next() {
        match c {
            '{' => {
                flush(&mut token, &mut clocks, depth);
                let mut comment = String::new();
                for c in chars.by_ref() {
                    if c == '}' {
                        break;
                    }
                    comment.push(c);
                }
                if depth == 0 {
                    if let (Some(last), Some(clock)) =
                        (clocks.last_mut(), clock_in_comment(&comment))
                    {
                        *last = Some(clock);
                    }
                }
            }
            '(' => {
                flush(&mut token, &mut clocks, depth);
                depth += 1;
            }
            ')' => {
                flush(&mut token, &mut clocks, depth);
                depth = depth.saturating_sub(1);
            }
            c if c.is_whitespace() => flush(&mut token, &mut clocks, depth),
            c => token.push(c),
        }
    }
    flush(&mut token, &mut clocks, depth);
    clocks
}

/// Tempo iniziale in secondi dal TimeControl ("180", "120+1"); None per corrispondenza o ignoto.
pub fn base_seconds(time_control: &str) -> Option<f64> {
    let tc = time_control.trim();
    if tc.contains('/') || tc == "-" {
        return None;
    }
    tc.split('+')
        .next()?
        .parse::<f64>()
        .ok()
        .filter(|s| *s > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks_on_the_mainline_only() {
        let text = "1. e4 { [%clk 0:02:59.9] } 1... e5 { [%clk 0:02:58] } \
                    ( 1... c5 { [%clk 0:01:00] } 2. Nf3 ) 2. Nf3 $1 { commento [%clk 0:02:55] } \
                    2... Nc6 3. Bb5 { [%clk 1:00:00] } 1-0";
        assert_eq!(
            mainline_clocks(text),
            vec![Some(179.9), Some(178.0), Some(175.0), None, Some(3600.0)]
        );
        assert_eq!(mainline_clocks(""), vec![]);
    }

    #[test]
    fn base_time_from_time_control() {
        assert_eq!(base_seconds("180"), Some(180.0));
        assert_eq!(base_seconds("120+1"), Some(120.0));
        assert_eq!(base_seconds("1/86400"), None);
        assert_eq!(base_seconds("-"), None);
        assert_eq!(base_seconds(""), None);
    }
}
