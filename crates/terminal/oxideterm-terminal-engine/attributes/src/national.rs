//! DEC national replacements affect only the indicated GL positions.
pub(super) fn map(id: u8, c: char) -> char {
    if !c.is_ascii() {
        return c;
    }
    let (keys, values) = match id {
        b'4' => ("#@[\\]{|}~", "£¾ĳ½|¨ƒ¼´"),
        b'C' | b'5' => ("[\\]^\x60{|}~", "ÄÖÅÜéäöåü"),
        b'R' | b'f' => ("#@[\\]{|}~", "£à°ç§éùè¨"),
        b'Q' | b'9' => ("@[\\]^\x60{|}~", "àâçêîôéùèû"),
        b'K' => ("@[\\]{|}~", "§ÄÖÜäöüß"),
        b'Y' => ("#@[\\]\x60{|}~", "£§°çéùàòèì"),
        b'E' | b'6' | 96 => ("@[\\]^\x60{|}~", "ÄÆØÅÜäæøåü"),
        b'P' => ("[\\]{|}", "ÃÇÕãçõ"),
        b'Z' => ("#@[\\]{|}", "£§¡Ñ¿°ñç"),
        b'H' | b'7' => ("@[\\]^\x60{|}~", "ÉÄÖÅÜéäöåü"),
        b'=' => ("#@[\\]^_\x60{|}~", "ùàéçêîèôäöüû"),
        b'T' => ("&@[\\]^\x60{|}~", "ğİŞÖÇÜĞşöçü"),
        b'h' => (
            "\x60abcdefghijklmnopqrstuvwxyz",
            "אבגדהוזחטיךכלםמןנסעףפץצקרשת",
        ),
        b'g' => ("abcdefghijklmnopqrstuvwx", "ΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡΣΤΥΦΧΨΩ"),
        _ => return c,
    };
    keys.find(c)
        .and_then(|i| values.chars().nth(i))
        .unwrap_or(c)
}
