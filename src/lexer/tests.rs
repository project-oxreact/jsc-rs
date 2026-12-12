// SPDX-License-Identifier: BSD-3-Clause

use super::*;
use TokenKind::{Eof, Error, Identifier, Keyword, PrivateName, Punctuator};

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

// Assert the scanner makes progress even on errors and that spans partition
// the complete input, including line breaks inside tokens and leading trivia.
fn collect(mut lexer: Lexer<'_>, length: usize) -> Vec<Token> {
    let mut tokens = Vec::new();
    loop {
        let mut pos = lexer.position();
        let token = lexer.next_token();
        assert_eq!(token.line_break_before, pos.line != token.span.start.line);
        for trivia in &token.leading {
            assert_eq!(trivia.span.start, pos);
            assert!(trivia.span.end.offset > pos.offset);
            pos = trivia.span.end;
        }
        assert_eq!(token.span.start, pos);
        assert_eq!(token.span.end, lexer.position());
        let eof = token.kind == Eof;
        assert_eq!(token.span.range().is_empty(), eof);
        assert!(lexer.position().offset <= length);
        tokens.push(token);
        if eof {
            assert_eq!(lexer.position().offset, length);
            assert_eq!(lexer.next_token().kind, Eof);
            return tokens;
        }
    }
}

fn both(bytes: &[u8], mode: Mode) -> Vec<Token> {
    let units: Vec<_> = bytes.iter().copied().map(u16::from).collect();
    let mut narrow = Lexer::latin1(bytes);
    let mut wide = Lexer::utf16(&units);
    narrow.mode = mode;
    wide.mode = mode;
    let tokens = collect(narrow, bytes.len());
    assert_eq!(tokens, collect(wide, bytes.len()));
    tokens
}

fn first(bytes: &[u8]) -> TokenKind {
    both(bytes, Mode::Script).remove(0).kind
}

#[test]
fn trivia_and_automatic_semicolon_boundaries() {
    let src = b"#!js\r\n \treturn /*a\rb*/\xa0++x//last";
    let tokens = both(src, Mode::Script);
    assert_eq!(tokens.len(), 4);
    assert_eq!(tokens[0].kind, Keyword("return"));
    assert_eq!(tokens[0].span.range(), 8..14);
    assert_eq!(tokens[0].leading[0].kind, TriviaKind::Hashbang);
    assert_eq!(tokens[0].leading[1].span.range(), 4..6);
    assert_eq!(tokens[0].leading[2].kind, TriviaKind::Whitespace);
    assert_eq!(tokens[0].span.start.line, 2);
    assert_eq!(tokens[0].span.start.column, 2);
    let inc = &tokens[1];
    assert_eq!(inc.kind, Punctuator("++"));
    assert!(inc.line_break_before);
    assert_eq!(inc.leading[1].kind, TriviaKind::BlockComment);
    assert_eq!(&src[inc.leading[1].span.range()], b"/*a\rb*/");
    assert_eq!(inc.span.start.line, 3);
    assert_eq!(inc.span.start.column, 4);
    assert!(!tokens[2].line_break_before);
    assert_eq!(tokens[3].leading[0].kind, TriviaKind::LineComment);
    assert_eq!(&src[tokens[3].leading[0].span.range()], b"//last");
    assert!(!tokens[3].line_break_before);
    let tokens = both(b"break //x\n --y\r\n", Mode::Script);
    assert_eq!(tokens[1].kind, Punctuator("--"));
    assert!(tokens[1].line_break_before);
    assert!(tokens[3].line_break_before);
}

#[test]
fn comments_respect_source_and_line_start() {
    let input = b"a<!-- x\n /*x*/ -->gone\nb-->c";
    let tokens = both(input, Mode::StrictScript);
    assert_eq!(tokens[1].kind, Identifier("b".into()));
    assert_eq!(
        tokens[1]
            .leading
            .iter()
            .filter(|t| t.kind == TriviaKind::HtmlComment)
            .count(),
        2
    );
    assert_eq!(tokens[2].kind, Punctuator("--"));
    assert_eq!(tokens[3].kind, Punctuator(">"));
    assert_eq!(both(input, Mode::Module)[1].kind, Punctuator("<"));
    assert_eq!(first(b" #!js"), Error(LexError::InvalidPrivateName));
    assert_eq!(first(b"/*/"), Error(LexError::UnterminatedComment));
    assert_eq!(first(b"/* **/ // trailing"), Eof);
}

#[test]
fn unicode_space_and_line_terminators() {
    let src =
        utf16("\u{feff}\u{1680}\u{2000}\u{200a}\u{202f}\u{205f}\u{3000}x//a\u{2028}y\u{2029}\n\rz");
    let tokens = collect(Lexer::utf16(&src), src.len());
    assert_eq!(tokens[0].span.range(), 7..8);
    assert!(!tokens[0].line_break_before);
    assert_eq!(tokens[1].span.start.line, 2);
    assert_eq!(tokens[2].span.start.line, 5);
    assert_eq!(tokens[2].leading.len(), 3);
    assert_eq!(first(&[0x85]), Error(LexError::UnexpectedCharacter));
    assert_eq!(first(&[0]), Error(LexError::UnexpectedCharacter));
}

#[test]
fn identifier_names_keywords_and_private_names() {
    let src = b"var $a_2 \xe9\xb7 \\u0069f #\\u{61} #class static await yield let async";
    let t = both(src, Mode::Script);
    assert_eq!(t[0].kind, Keyword("var"));
    assert_eq!(t[1].kind, Identifier("$a_2".into()));
    assert_eq!(t[2].kind, Identifier("é·".into()));
    assert_eq!(t[3].kind, Keyword("if"));
    assert!(t[3].escaped);
    assert_eq!(t[4].kind, PrivateName("#a".into()));
    assert!(t[4].escaped);
    assert_eq!(t[5].kind, PrivateName("#class".into()));
    assert!(!t[5].escaped);
    assert_eq!(t[6].kind, Identifier("static".into()));
    assert_eq!(t[7].kind, Keyword("await"));
    assert_eq!(t[8].kind, Keyword("yield"));
    assert_eq!(t[9].kind, Keyword("let"));
    assert_eq!(t[10].kind, Identifier("async".into()));
    assert_eq!(both(src, Mode::Module)[6].kind, Keyword("static"));
    assert_eq!(first(b"#0"), Error(LexError::InvalidPrivateName));
}

#[test]
fn identifier_properties_and_surrogates() {
    let src = utf16("𐐀π\u{301}\u{200c}\u{200d}9 #𐐀 ℘ \\u{10400} a\\u0030");
    let t = collect(Lexer::utf16(&src), src.len());
    assert_eq!(t[0].span.range(), 0..7);
    assert_eq!(t[0].kind, Identifier("𐐀π\u{301}\u{200c}\u{200d}9".into()));
    assert_eq!(t[1].span.range(), 8..11);
    assert_eq!(t[1].kind, PrivateName("#𐐀".into()));
    assert_eq!(t[2].kind, Identifier("℘".into()));
    assert_eq!(t[3].kind, Identifier("𐐀".into()));
    assert_eq!(t[4].kind, Identifier("a0".into()));
    for bad in [
        r"\u0030",
        r"\u200c",
        r"\uD800\uDC00",
        r"a\u0021",
        r"\u{}",
        r"\u{110000}",
        r"\u01z0",
        r"\x41",
        r"abc\",
    ] {
        assert!(matches!(first(bad.as_bytes()), Error(_)), "{bad}");
    }
    let bad = [0xd800, 0x20, 0xdc00, 0xd83d, 0xde00, 0xd800];
    let t = collect(Lexer::utf16(&bad), bad.len());
    assert_eq!(t[0].kind, Error(LexError::InvalidEncoding));
    assert_eq!(t[1].kind, Error(LexError::InvalidEncoding));
    assert_eq!(t[2].kind, Error(LexError::UnexpectedCharacter));
    assert_eq!(t[2].span.range(), 3..5);
    assert_eq!(t[3].kind, Error(LexError::InvalidEncoding));
}

#[test]
fn punctuators_use_longest_match() {
    let all = "{ } ( ) [ ] . ... ; , < > <= >= == != === !== + - * ** / % ++ -- << >> >>> & | ^ ! ~ && || ?? ? ?. : = += -= *= **= /= %= <<= >>= >>>= &= |= ^= &&= ||= ??= =>";
    let t = both(all.as_bytes(), Mode::Script);
    assert_eq!(t.len(), all.split_whitespace().count() + 1);
    for (token, expected) in t.iter().zip(all.split_whitespace()) {
        assert_eq!(token.kind, Punctuator(expected));
        assert_eq!(&all[token.span.range()], expected);
    }
    let t = both(b"x?.5:1..x?.y", Mode::Script);
    assert_eq!(t[1].kind, Punctuator("?"));
    assert_eq!(t[2].span.range(), 2..4);
    assert_eq!(t[4].span.range(), 5..7);
    assert_eq!(t[5].kind, Punctuator("."));
    assert_eq!(t[7].kind, Punctuator("?."));
}

#[test]
fn number_values_and_classification() {
    for (s, value, radix, integer, legacy) in [
        ("0", 0.0, 10, true, false),
        ("1.", 1.0, 10, false, false),
        ("1.e5", 1e5, 10, false, false),
        (".5E-2", 0.005, 10, false, false),
        ("12e-1", 1.2, 10, false, false),
        ("1_2e+0_1", 120.0, 10, true, false),
        ("1_0.0_5", 10.05, 10, false, false),
        ("0B1_01", 5.0, 2, true, false),
        ("0o7_0", 56.0, 8, true, false),
        ("0Xa_B", 171.0, 16, true, false),
        ("077", 63.0, 8, true, true),
        ("018.2", 18.2, 10, false, true),
        ("09e1", 90.0, 10, true, true),
        ("9007199254740993", 9007199254740992.0, 10, true, false),
        ("1e310", f64::INFINITY, 10, false, false),
        ("5e-324", f64::from_bits(1), 10, false, false),
        ("1e-400", 0.0, 10, true, false),
    ] {
        let t = both(s.as_bytes(), Mode::Script);
        assert_eq!(t[0].span.range(), 0..s.len(), "{s}");
        assert_eq!(
            t[0].kind,
            TokenKind::Number {
                value,
                radix,
                integer,
                legacy
            },
            "{s}"
        );
    }
}

#[test]
fn long_radix_literals_round_once() {
    let halfway = format!("0b1{}1{}", "0".repeat(52), "0".repeat(80));
    let above = format!("{}1", &halfway[..halfway.len() - 1]);
    let base = 2_f64.powi(133);
    for (s, expected) in [
        (halfway, base),
        (above, base.next_up()),
        (format!("0x1{}", "0".repeat(300)), f64::INFINITY),
        (format!("0o{}1", "0".repeat(500)), 1.0),
    ] {
        let TokenKind::Number { value, .. } = first(s.as_bytes()) else {
            panic!("{s}")
        };
        assert_eq!(value.to_bits(), expected.to_bits());
    }
}

#[test]
fn bigint_digits_are_lossless() {
    for (s, digits, radix) in [
        ("0n", "0", 10),
        (
            "1_23456789012345678901234567890n",
            "123456789012345678901234567890",
            10,
        ),
        ("0x00_AB_cdn", "00ABcd", 16),
        ("0b11_0n", "110", 2),
        ("0O7_7n", "77", 8),
    ] {
        assert_eq!(
            first(s.as_bytes()),
            TokenKind::BigInt {
                digits: digits.into(),
                radix
            }
        );
    }
}

#[test]
fn invalid_numeric_literals() {
    for bad in [
        "1__0", "0_", "1_", "1_.0", "0_1", "08_0", "1._0", ".1_", "1e", "2e+", "1e_2", "1e-1_",
        "0x", "0x_ff", "0b2", "0B12", "0o78", "0o7_", "12foo", "1$", r"1\u0061", "01n", "09n",
        "1.0n", "1e2n", "1n0", "1nn", "0xfnx",
    ] {
        assert!(matches!(first(bad.as_bytes()), Error(_)), "{bad}");
    }
    for bad in ["00", "078", "09e0", "08.5"] {
        assert_eq!(
            both(bad.as_bytes(), Mode::StrictScript)[0].kind,
            Error(LexError::StrictLeadingZero)
        );
    }
    assert_eq!(
        Lexer::utf16(&utf16(".3𐐀")).next_token().kind,
        Error(LexError::IdentifierAfterNumber)
    );
}

#[test]
fn string_escapes_retain_utf16_code_units() {
    let s = br#""\b\f\n\r\t\v\0\xE9\u00e9\u{00001f600}\uD800\u{dc00}\z\\\"'""#;
    let mut expected = utf16("\x08\x0c\n\r\t\x0b\0éé😀");
    expected.extend([0xd800, 0xdc00]);
    expected.extend(utf16("z\\\"'"));
    let t = both(s, Mode::Script);
    assert_eq!(t[0].kind, TokenKind::String(expected));
    assert!(t[0].escaped);
    let units = [39, 0xdc00, 0, 0xd800, 39];
    assert_eq!(
        Lexer::utf16(&units).next_token().kind,
        TokenKind::String(units[1..4].to_vec())
    );
    assert_eq!(first(b"'\0\xff'"), TokenKind::String(vec![0, 255]));
}

#[test]
fn string_line_continuations_and_separators() {
    let src = utf16("'a\\\r\nb\\\nc\\\rd\\\u{2028}e\u{2029}f\u{2028}g'x");
    let t = collect(Lexer::utf16(&src), src.len());
    assert_eq!(
        t[0].kind,
        TokenKind::String(utf16("abcde\u{2029}f\u{2028}g"))
    );
    assert_eq!(t[1].span.start.line, 7);
    assert_eq!(t[1].span.start.column, 2);
    assert!(!t[1].line_break_before);
    assert_eq!(first(b"'x\ny'"), Error(LexError::NewlineInString));
    assert_eq!(first(b"\"x"), Error(LexError::UnterminatedString));
    for bad in [r"'\x1'", r"'\u12z0'", r"'\u{}'", r"'\u{110000}'", "'\\"] {
        assert!(matches!(first(bad.as_bytes()), Error(_)), "{bad}");
    }
}

#[test]
fn strict_and_sloppy_numeric_escapes() {
    assert_eq!(
        first(br"'\377\400\08\9'"),
        TokenKind::String(vec![255, 32, 48, 0, 56, 57])
    );
    for bad in [
        br"'\1'".as_slice(),
        br"'\8'",
        br"'\9'",
        br"'\00'",
        br"'\09'",
    ] {
        assert_eq!(
            both(bad, Mode::Module)[0].kind,
            Error(LexError::StrictNumericEscape)
        );
    }
    assert_eq!(
        both(br"'\0a'", Mode::StrictScript)[0].kind,
        TokenKind::String(vec![0, 97])
    );
}

#[test]
fn regexp_goal_handles_classes_and_escaped_slashes() {
    let mut lexer = Lexer::latin1(br" /*a*/ /=a[/\\]\/b/gi +");
    assert_eq!(lexer.clone().next_token().kind, Punctuator("/="));
    let re = lexer.next_with_goal(Goal::RegExp);
    assert_eq!(
        re.kind,
        TokenKind::RegExp {
            pattern: utf16(r"=a[/\\]\/b"),
            flags: "gi".into()
        }
    );
    assert_eq!(re.span.start.offset, 7);
    assert_eq!(lexer.next_token().kind, Punctuator("+"));
    for src in ["/[a/", "/foo\\\n/", "/a\u{2028}/"] {
        assert_eq!(
            Lexer::utf16(&utf16(src)).next_with_goal(Goal::RegExp).kind,
            Error(LexError::UnterminatedRegExp)
        );
    }
    assert_eq!(
        Lexer::utf16(&utf16("/a/π"))
            .next_with_goal(Goal::RegExp)
            .kind,
        Error(LexError::InvalidRegExpFlag)
    );
}

#[test]
fn templates_keep_raw_and_cooked_chunks() {
    let mut lexer = Lexer::latin1(b"`a\r\nb\\\rc\\n${x }\\x4${y}\\``");
    let head = lexer.next_token();
    assert_eq!(
        head.kind,
        TokenKind::Template {
            raw: utf16("a\nb\\\nc\\n"),
            cooked: Some(utf16("a\nbc\n")),
            tail: false
        }
    );
    assert_eq!(head.span.end.line, 3);
    assert_eq!(lexer.next_token().kind, Identifier("x".into()));
    assert_eq!(
        lexer.next_with_goal(Goal::TemplateTail).kind,
        TokenKind::Template {
            raw: utf16(r"\x4"),
            cooked: None,
            tail: false
        }
    );
    assert_eq!(lexer.next_token().kind, Identifier("y".into()));
    assert_eq!(
        lexer.next_with_goal(Goal::RegExpOrTemplateTail).kind,
        TokenKind::Template {
            raw: utf16("\\`"),
            cooked: Some(utf16("`")),
            tail: true
        }
    );
    assert_eq!(lexer.next_token().kind, Eof);
    assert_eq!(first(b"`abc"), Error(LexError::UnterminatedTemplate));
    assert!(matches!(
        first(br"`\8`"),
        TokenKind::Template { cooked: None, .. }
    ));
}

#[test]
fn all_single_units_terminate_and_latin1_matches_widened_input() {
    for byte in 0..=255 {
        both(&[byte], Mode::Script);
        both(&[b'a', byte, b'0'], Mode::Module);
        both(&[b'\'', b'\\', byte, b'\''], Mode::Script);
    }
    for unit in 256..=u16::MAX {
        collect(Lexer::utf16(&[unit]), 1);
    }
}

#[test]
fn comment_directives_preserve_offsets_and_override_prior_values() {
    let src = b"//# sourceURL=  script.js \r\n//@ sourceMappingURL=a.map\nx\n//# sourceURL=bad url";
    let mut lexer = Lexer::latin1(src);
    assert_eq!(lexer.next_token().kind, Identifier("x".into()));
    assert_eq!(&src[lexer.source_url().unwrap()], b"script.js");
    assert_eq!(&src[lexer.source_mapping_url().unwrap()], b"a.map");
    let eof = lexer.next_token();
    assert_eq!(eof.kind, Eof);
    assert_eq!(&src[eof.leading[1].span.range()], b"//# sourceURL=bad url");
    assert_eq!(lexer.source_url(), None);
    assert_eq!(&src[lexer.source_mapping_url().unwrap()], b"a.map");

    let wide = utf16("//#\u{a0}sourceURL=𐐀.js\u{2028}//#  sourceURL=ignored");
    let mut lexer = Lexer::utf16(&wide);
    assert_eq!(lexer.next_token().kind, Eof);
    assert_eq!(wide[lexer.source_url().unwrap()], utf16("𐐀.js"));
}

#[test]
fn invalid_surrogates_in_names_fail_the_whole_token() {
    let bad = [97, 0xd800, 32, 98, 0xdc00, 32, 99, 0xd83d, 0xde00];
    let t = collect(Lexer::utf16(&bad), bad.len());
    assert_eq!(t[0].kind, Error(LexError::InvalidEncoding));
    assert_eq!(t[0].span.range(), 0..2);
    assert_eq!(t[1].kind, Error(LexError::InvalidEncoding));
    assert_eq!(t[1].span.range(), 3..5);
    assert_eq!(t[2].kind, Error(LexError::InvalidIdentifierCharacter));
    assert_eq!(t[2].span.range(), 6..9);
}
