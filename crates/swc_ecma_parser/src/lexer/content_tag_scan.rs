//! Finds content tags with the lexer alone, for a file the parser cannot
//! read.
//!
//! When a file has a syntax error, the parser stops and returns no syntax
//! tree, so none of its content tags can be found that way. The lexer can
//! still read the file from start to end. The few places where it needs the
//! parser's help are handled here: whether a `/` starts a regex, and where a
//! template literal continues after a `${...}`.

use swc_common::{input::StringInput, BytePos, Spanned};

use super::{ContentTagParser, Lexer, OpenTag, Token, TokenValue};
use crate::{error::Error, input::Tokens, Syntax};

/// A content tag found by [scan_content_tags].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ScannedContentTag {
    pub open: OpenTag,
    /// The byte offset of the `<` of the closing tag.
    pub end: usize,
    /// The byte offset just after the closing tag.
    pub close_end: usize,
    /// Whether the content tag is directly inside the body of a `class`, so
    /// is probably a class member. Without the parser this is a guess, which
    /// can be wrong in a file that is broken near the class.
    pub in_class_body: bool,
}

/// What [scan_content_tags] found.
#[derive(Debug, Default)]
#[non_exhaustive]
pub struct ContentTagScan {
    pub tags: Vec<ScannedContentTag>,
    /// The errors the lexer reported, including any from finding where a
    /// content tag ends.
    pub errors: Vec<Error>,
}

/// Finds the content tags in `input` without parsing it, so they can be
/// found even when the file has a syntax error.
///
/// The lexer cannot always tell what a `/` means without the parser. A `/`
/// is read as the start of a regex when the token before it allows an
/// expression to start, or when it follows the `)` of an `if`, `for`,
/// `while` or `with`. That covers ordinary code, but a regex in an unusual
/// place can be read as a division, and the regex's content as code.
pub fn scan_content_tags(
    syntax: Syntax,
    input: StringInput<'_>,
    parser: &dyn ContentTagParser,
) -> ContentTagScan {
    let input_start = input.start_pos();
    let mut lexer =
        Lexer::new(syntax, Default::default(), input, None).with_content_tag_parser(parser);
    lexer.recover_content_tags = true;
    let offset = |pos: BytePos| (pos - input_start).0 as usize;

    let mut scan = ContentTagScan::default();
    let mut regex_allowed = true;
    // For each open `(`, whether it follows `if`, `for`, `while` or `with`.
    let mut parens: Vec<bool> = vec![];
    // For each open `{`, whether it starts the body of a class.
    let mut braces: Vec<bool> = vec![];
    let mut class_pending = false;
    // For each open `${` in a template literal, how many `{` are open inside
    // it.
    let mut substitutions: Vec<usize> = vec![];
    let mut prev: Option<Token> = None;
    // Whether the token being read was asked for as a regex.
    let mut regex_requested = false;
    // Where the last error token started, to stop if errors stop advancing.
    let mut last_error: Option<BytePos> = None;
    // The content tag being read, and whether it is in a class body.
    let mut open: Option<(OpenTag, bool)> = None;
    let mut end = 0;

    while let Some(next) = lexer.next() {
        let mut token = next.token;
        // The lexer reads a regex from the requested position until it is
        // told to stop, even when the regex is not valid.
        if regex_requested {
            lexer.set_next_regexp(None);
            regex_requested = false;
        }
        match token {
            Token::Error => {
                if let Some(TokenValue::Error(error)) = lexer.take_token_value() {
                    scan.errors.push(error);
                }
                // An error that does not move the lexer forward would repeat
                // forever, so scanning stops there.
                if last_error == Some(next.span.lo) {
                    break;
                }
                last_error = Some(next.span.lo);
                // A content tag whose end could not be found is dropped.
                open = None;
                continue;
            }
            Token::Slash | Token::DivEq if regex_allowed => {
                lexer.set_next_regexp(Some(next.span.lo));
                regex_requested = true;
                continue;
            }
            Token::TemplateHead | Token::TemplateMiddle => substitutions.push(0),
            Token::LParen => parens.push(matches!(
                prev,
                Some(Token::If | Token::For | Token::While | Token::With)
            )),
            Token::Class => class_pending = true,
            Token::LBrace | Token::DollarLBrace => {
                braces.push(class_pending);
                class_pending = false;
                if let Some(depth) = substitutions.last_mut() {
                    *depth += 1;
                }
            }
            Token::RBrace => match substitutions.last_mut() {
                // This `}` closes a `${`, so the template literal continues.
                Some(0) => {
                    substitutions.pop();
                    token = lexer.rescan_template_token(next.span.lo, false).token;
                    if token == Token::TemplateMiddle {
                        substitutions.push(0);
                    }
                }
                depth => {
                    if let Some(depth) = depth {
                        *depth -= 1;
                    }
                    braces.pop();
                }
            },
            Token::ContentTagStart => {
                if let Some(tag) = lexer.state.open_content_tag.clone() {
                    open = Some((tag, braces.last() == Some(&true)));
                }
            }
            Token::ContentTagContent => end = offset(next.span.hi),
            Token::ContentTagEnd => {
                if let Some((tag, in_class_body)) = open.take() {
                    scan.tags.push(ScannedContentTag {
                        open: tag,
                        end,
                        close_end: offset(next.span.hi),
                        in_class_body,
                    });
                }
            }
            _ => {}
        }

        regex_allowed = match token {
            Token::RParen => parens.pop().unwrap_or(false),
            token => token.before_expr(),
        };
        prev = Some(token);
    }

    scan.errors.extend(lexer.take_errors());
    scan.errors.sort_by_key(|error| error.span().lo);
    scan
}

#[cfg(test)]
mod tests {
    use swc_common::{input::StringInput, BytePos};

    use super::{scan_content_tags, ContentTagScan};
    use crate::{
        error::SyntaxError,
        lexer::{ContentTagError, ContentTagParser, OpenTag},
        Syntax,
    };

    /// Reads the given tags, and can make `find_end` fail.
    struct Tags {
        tags: Vec<String>,
        fail: bool,
    }

    impl ContentTagParser for Tags {
        fn tags(&self) -> &[String] {
            &self.tags
        }

        fn find_end(&self, source: &str, open: &OpenTag) -> Result<usize, ContentTagError> {
            if self.fail {
                Err(ContentTagError::new(
                    open.content_start,
                    "cannot find the end",
                ))
            } else {
                crate::lexer::find_first_closing_tag(source, open)
            }
        }
    }

    fn scan_with(src: &str, parser: &Tags) -> ContentTagScan {
        // A fresh source map starts its first file at byte position 1.
        let input = StringInput::new(src, BytePos(1), BytePos(1 + src.len() as u32));
        scan_content_tags(Syntax::Typescript(Default::default()), input, parser)
    }

    fn scan(src: &str) -> ContentTagScan {
        scan_with(
            src,
            &Tags {
                tags: vec!["template".into()],
                fail: false,
            },
        )
    }

    // The contents of each content tag found.
    fn contents(src: &str) -> Vec<&str> {
        scan(src)
            .tags
            .iter()
            .map(|tag| &src[tag.open.content_start..tag.end])
            .collect()
    }

    #[test]
    fn finds_templates_around_a_syntax_error() {
        assert_eq!(
            contents(
                "const T = <template>hi</template>;\nconst a =;\nconst U = \
                 <template>yo</template>;"
            ),
            ["hi", "yo"]
        );
    }

    #[test]
    fn finds_templates_after_an_unclosed_call() {
        assert_eq!(
            contents(
                "const T = <template>hi</template>;\nfoo(\nconst U = <template>yo</template>;"
            ),
            ["hi", "yo"]
        );
    }

    #[test]
    fn finds_templates_after_an_unclosed_brace() {
        assert_eq!(
            contents(
                "class A {\n  <template>hi</template>\n  foo() {\n}\nconst U = \
                 <template>yo</template>;"
            ),
            ["hi", "yo"]
        );
    }

    #[test]
    fn finds_templates_after_an_unterminated_string() {
        assert_eq!(
            contents("const s = 'abc\nconst T = <template>hi</template>;"),
            ["hi"]
        );
    }

    #[test]
    fn ignores_templates_in_strings_and_comments() {
        assert_eq!(
            contents(
                "const s = '<template>no</template>';\n// <template>no</template>\n/* \
                 <template>no</template> */\nconst T = <template>hi</template>;"
            ),
            ["hi"]
        );
    }

    #[test]
    fn ignores_templates_in_regexes() {
        assert_eq!(
            contents("const r = /<template>no<\\/template>/;\nconst T = <template>hi</template>;"),
            ["hi"]
        );
    }

    #[test]
    fn reads_a_regex_after_the_condition_of_an_if() {
        assert_eq!(
            contents(
                "if (x) /<template>no<\\/template>/.test(y);\nwhile (x) /a/;\nconst T = \
                 <template>hi</template>;"
            ),
            ["hi"]
        );
    }

    #[test]
    fn reads_division_after_an_expression() {
        assert_eq!(
            contents("const x = a / b / (c) / 2;\nconst T = <template>hi</template>;"),
            ["hi"]
        );
    }

    #[test]
    fn ignores_templates_in_template_literals() {
        assert_eq!(
            contents(
                "const s = `${a}<template>no</template>${ {b: 1}.b \
                 }<template>no</template>`;\nconst T = <template>hi</template>;"
            ),
            ["hi"]
        );
    }

    #[test]
    fn finds_templates_inside_template_literal_substitutions() {
        assert_eq!(
            contents("const s = `a${ <template>hi</template> }b`;"),
            ["hi"]
        );
    }

    #[test]
    fn reports_offsets_and_names() {
        let src = "let x = <template>hi</template>;";
        let tag = &scan(src).tags[0];
        assert_eq!(tag.open, OpenTag::new("template", 8, 18));
        assert_eq!(tag.end, 20);
        assert_eq!(tag.close_end, 31);
        assert_eq!(&src[tag.end..tag.close_end], "</template>");
    }

    #[test]
    fn several_tag_names() {
        let src = "let a = <template>x</template>; let b = <style>y</style>;";
        let scanned = scan_with(
            src,
            &Tags {
                tags: vec!["template".into(), "style".into()],
                fail: false,
            },
        );
        assert_eq!(
            scanned
                .tags
                .iter()
                .map(|tag| (
                    tag.open.name.as_str(),
                    &src[tag.open.content_start..tag.end]
                ))
                .collect::<Vec<_>>(),
            [("template", "x"), ("style", "y")]
        );
    }

    #[test]
    fn guesses_class_members() {
        let src = "class A extends B {\n  <template>member</template>\n  x = \
                   <template>field</template>;\n  foo() { return <template>method</template>; \
                   }\n}\nconst T = <template>expression</template>;";
        let scanned = scan(src);
        assert_eq!(
            scanned
                .tags
                .iter()
                .map(|tag| (&src[tag.open.content_start..tag.end], tag.in_class_body))
                .collect::<Vec<_>>(),
            [
                ("member", true),
                ("field", true),
                ("method", false),
                ("expression", false)
            ]
        );
    }

    #[test]
    fn falls_back_to_the_first_closing_tag_when_find_end_fails() {
        let src = "let x = <template>a</template>b</template>;";
        let scanned = scan_with(
            src,
            &Tags {
                tags: vec!["template".into()],
                fail: true,
            },
        );
        assert_eq!(scanned.tags.len(), 1);
        assert_eq!(
            &src[scanned.tags[0].open.content_start..scanned.tags[0].end],
            "a"
        );
        // The text after the first closing tag, `b</template>`, is then read
        // as JavaScript, which has errors of its own.
        assert_eq!(
            scanned.errors[0].kind(),
            &SyntaxError::ContentTag("cannot find the end".into())
        );
    }

    #[test]
    fn skips_a_template_with_no_closing_tag() {
        let scanned = scan("let x = <template>a;\nlet y = 1;");
        assert!(scanned.tags.is_empty());
        assert!(matches!(
            scanned.errors[0].kind(),
            SyntaxError::ContentTagNotClosed(message) if message.contains("closing")
        ));
    }

    #[test]
    fn a_template_with_no_closing_tag_does_not_hide_later_ones() {
        // The first `<template>` has no closing tag of its own before the
        // second, so it ends at the second's closing tag. What matters is
        // that scanning carries on.
        assert_eq!(
            contents(
                "let x = <template>a;\nlet y = <template>b</template>;\nlet z = \
                 <template>c</template>;"
            )
            .last(),
            Some(&"c")
        );
    }
}
