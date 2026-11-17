use std::hint::black_box;

use swc_atoms::atom;
use swc_common::{comments::SingleThreadedComments, BytePos, FileName, SourceMap, DUMMY_SP};
use swc_ecma_visit::assert_eq_ignore_span;

use super::*;
use crate::{parse_file_as_expr, EsSyntax, TsSyntax};

fn program(src: &'static str) -> Program {
    test_parser(src, Default::default(), |p| p.parse_program())
}

/// Assert that Parser.parse_program returns [Program::Module].
fn module(src: &'static str) -> Module {
    program(src).expect_module()
}

/// Assert that Parser.parse_program returns [Program::Script].
fn script(src: &'static str) -> Script {
    program(src).expect_script()
}

/// Assert that Parser.parse_program returns [Program::Module] and has errors.
#[track_caller]
fn assert_module_error(src: &'static str) -> Module {
    test_parser(src, Default::default(), |p| {
        let program = p.parse_program()?;

        let errors = p.take_errors();
        assert_ne!(errors, Vec::new());

        let module = program.expect_module();

        Ok(module)
    })
}

/// Assert that Parser.parse_program returns [Program::Script] and has errors.
#[track_caller]
fn assert_script_error(src: &'static str) -> Script {
    test_parser(src, Default::default(), |p| {
        let program = p.parse_program()?;

        let errors = p.take_errors();
        assert_ne!(errors, Vec::new());

        let script = program.expect_script();

        Ok(script)
    })
}

#[test]
fn parse_program_module_01() {
    module("import 'foo';");
    module("export const a = 1;");
}

#[test]
fn parse_program_script_01() {
    script("let a = 5;");
    script("function foo() {}");
    script("const a = 00176;");
}

#[test]
fn parse_program_unambiguous_await() {
    for source in [
        "await(undefined);",
        "await + 0;",
        "await - 0;",
        "await * 2;",
        "await ** 2;",
        "await = 2;",
        "await++;",
        "await < 2;",
        "await && value;",
        "await\n0;",
        "await[0];",
        "await`template`;",
        "await / 1 / u; var await = 1, u = 1;",
        "await.foo;",
        "await => 0;",
        "await in object;",
        "await instanceof Promise;",
        "for (await of values) {}",
        "function f() { await(undefined); }",
        "function f(value = await(undefined)) {}",
        "const f = () => await(undefined);",
        "async function f() { await value; }",
        "async function f() { for await (const value of values) {} }",
        "class C { field = await(undefined); }",
    ] {
        script(source);
    }

    for source in [
        "await value;",
        "{ await value; }",
        "for await (const value of values) {}",
        "await + 0; export {};",
        "await(undefined); export {};",
    ] {
        module(source);
    }

    assert_module_error("function f() { await(undefined); } export {};");
    assert_module_error("class C { field = await(undefined); } export {};");
    assert_module_error("async (x = await(undefined)) => {};");
    assert_script_error("class C { field = await value; }");
    assert_script_error("class C { static { await value; } }");

    for source in [
        "await as unknown;",
        "await satisfies unknown;",
        "await! + 1;",
    ] {
        test_parser(source, Syntax::Typescript(TsSyntax::default()), |p| {
            p.parse_program().map(Program::expect_script)
        });
    }
}

#[test]
fn parse_program_await_call_argument_as_script_call_expression() {
    let script = script(
        r#"
        function await() {}
        import("./fixture.js", await(undefined));
        "#,
    );

    let Stmt::Expr(ExprStmt { expr, .. }) = &script.body[1] else {
        panic!("expected a dynamic import expression statement")
    };
    let Expr::Call(import_call) = &**expr else {
        panic!("expected a dynamic import call")
    };
    let Expr::Call(await_call) = &*import_call.args[1].expr else {
        panic!("expected the second argument to be a call expression")
    };
    let Callee::Expr(callee) = &await_call.callee else {
        panic!("expected an expression callee")
    };
    let Expr::Ident(callee) = &**callee else {
        panic!("expected an identifier callee")
    };

    assert_eq!(callee.sym, "await");
}

#[test]
fn parse_program_retry_preserves_comments_once() {
    let comments = SingleThreadedComments::default();
    test_parser_comment(
        &comments,
        "/* leading */ await(undefined); // trailing",
        Default::default(),
        |p| p.parse_program(),
    );

    let (leading, trailing) = comments.take_all();
    let leading_count: usize = leading.borrow().values().map(Vec::len).sum();
    let trailing_count: usize = trailing.borrow().values().map(Vec::len).sum();

    assert_eq!(leading_count + trailing_count, 2);
}

#[test]
fn parse_program_module_02() {
    module(
        "
        function foo() {}
        export default foo;
        ",
    );
    module(
        "
        export function foo() {}
        export default foo;
        ",
    );
}

#[test]
fn parse_program_module_error_01() {
    assert_module_error(
        "
        const a = 01234;
        export default a;
        ",
    );
}

#[test]
fn issue_1813() {
    test_parser(
        "\\u{cccccccccsccccccQcXt[uc(~).const[uctor().const[uctor())tbr())",
        Default::default(),
        |p| {
            p.parse_program().expect_err("should fail");

            Ok(())
        },
    )
}

#[test]
fn parse_module_export_named_span() {
    let m = module("export function foo() {}");
    if let ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(ExportDecl { span, .. })) = &m.body[0] {
        assert_eq!(span.lo, BytePos(1));
    } else {
        panic!("expected ExportDecl");
    }
}

#[test]
fn parse_module_export_default_fn_span() {
    let m = module("export default function foo() {}");
    if let ModuleItem::ModuleDecl(ModuleDecl::ExportDefaultDecl(ExportDefaultDecl {
        span, ..
    })) = &m.body[0]
    {
        assert_eq!(span.lo, BytePos(1));
        assert_eq!(span.hi, BytePos(33));
    } else {
        panic!("expected ExportDefaultDecl");
    }
}

#[test]
fn parse_module_export_default_async_fn_span() {
    let m = module("export default async function foo() {}");
    if let ModuleItem::ModuleDecl(ModuleDecl::ExportDefaultDecl(ExportDefaultDecl {
        span, ..
    })) = &m.body[0]
    {
        assert_eq!(span.lo, BytePos(1));
        assert_eq!(span.hi, BytePos(39));
    } else {
        panic!("expected ExportDefaultDecl");
    }
}

#[test]
fn parse_module_export_default_class_span() {
    let m = module("export default class Foo {}");
    if let ModuleItem::ModuleDecl(ModuleDecl::ExportDefaultDecl(ExportDefaultDecl {
        span, ..
    })) = &m.body[0]
    {
        assert_eq!(span.lo, BytePos(1));
        assert_eq!(span.hi, BytePos(28));
    } else {
        panic!("expected ExportDefaultDecl");
    }
}

#[test]
fn issue_1878() {
    // file with only comments should have the comments
    // in the leading map instead of the trailing
    {
        let c = SingleThreadedComments::default();
        let s = "
            // test
        ";
        let _ = super::test_parser_comment(&c, s, Syntax::Typescript(Default::default()), |p| {
            p.parse_typescript_module()
        });

        let (leading, trailing) = c.take_all();
        assert!(trailing.borrow().is_empty());
        assert_eq!(leading.borrow().len(), 1);
        assert!(leading.borrow().get(&BytePos(1)).is_some());
    }

    // file with shebang and comments should still work with the comments trailing
    // the shebang
    {
        let c = SingleThreadedComments::default();
        let s = "#!/foo/bar
            // test
        ";
        let _ = super::test_parser_comment(&c, s, Syntax::Typescript(Default::default()), |p| {
            p.parse_typescript_module()
        });

        let (leading, trailing) = c.take_all();
        assert!(leading.borrow().is_empty());
        assert_eq!(trailing.borrow().len(), 1);
        assert!(trailing.borrow().get(&BytePos(11)).is_some());
    }
}

#[test]
fn issue_2264_1() {
    let c = SingleThreadedComments::default();
    let s = "
        const t = <Switch>
            // 1
            /* 2 */
        </Switch>
    ";
    let _ = super::test_parser_comment(
        &c,
        s,
        Syntax::Typescript(TsSyntax {
            tsx: true,
            ..Default::default()
        }),
        |p| p.parse_typescript_module(),
    );

    let (_leading, trailing) = c.take_all();
    // assert!(leading.borrow().is_empty());
    assert!(trailing.borrow().is_empty());
}

#[test]
fn issue_2264_2() {
    let c = SingleThreadedComments::default();
    let s = "
        const t = <Switch>
            // 1
            /* 2 */
        </Switch>
    ";
    let _ = super::test_parser_comment(
        &c,
        s,
        Syntax::Es(EsSyntax {
            jsx: true,
            ..Default::default()
        }),
        |p| p.parse_module(),
    );

    let (leading, trailing) = c.take_all();
    assert!(leading.borrow().is_empty());
    assert!(trailing.borrow().is_empty());
}

#[test]
fn should_only_has_one_block_comment() {
    let c = SingleThreadedComments::default();
    let s = "
/** block comment */
import h from 'h';
<div></div>
";
    let _ = super::test_parser_comment(
        &c,
        s,
        Syntax::Typescript(TsSyntax {
            tsx: true,
            ..Default::default()
        }),
        |p| p.parse_typescript_module(),
    );

    let (leading, trailing) = c.take_all();

    assert!(!leading.borrow().is_empty());
    for leading in leading.borrow().values() {
        assert_eq!(leading.len(), 1);
    }
    assert!(trailing.borrow().is_empty());
}

#[test]
fn issue_2264_3() {
    let c = SingleThreadedComments::default();
    let s = "const foo = <h1>/* no */{/* 1 */ bar /* 2 */}/* no */</h1>;";
    let _ = super::test_parser_comment(
        &c,
        s,
        Syntax::Typescript(TsSyntax {
            tsx: true,
            ..Default::default()
        }),
        |p| p.parse_typescript_module(),
    );

    let (leading, trailing) = c.take_all();

    assert!(leading.borrow().is_empty());
    assert_eq!(trailing.borrow().len(), 2);
    assert_eq!(trailing.borrow().get(&BytePos(26)).unwrap().len(), 1);
    assert_eq!(trailing.borrow().get(&BytePos(37)).unwrap().len(), 1);
}

#[test]
fn issue_2339_1() {
    let c = SingleThreadedComments::default();
    // Use `<T,>` instead of `<T>` because `<T>` is ambiguous with JSX in TSX mode
    let s = "
        const t = <T,>() => {
            // 1
            /* 2 */
            test;
        };
    ";
    let _ = super::test_parser_comment(
        &c,
        s,
        Syntax::Typescript(TsSyntax {
            tsx: true,
            ..Default::default()
        }),
        |p| p.parse_typescript_module(),
    );

    let (leading, trailing) = c.take_all();
    assert_eq!(leading.borrow().len(), 1);
    // Adjusted byte position due to trailing comma in `<T,>`
    assert_eq!(leading.borrow().get(&BytePos(81)).unwrap().len(), 2);
    assert!(trailing.borrow().is_empty());
}

/// Test that `<T>() => {}` is invalid in TSX mode (issue #10598)
/// TypeScript treats `<T>` as JSX in .tsx files, so this syntax should fail.
#[test]
fn issue_10598() {
    // In TSX mode, `<T>() => {}` should fail because `<T>` looks like JSX
    let s = "const t = <T>() => { test; };";
    let result = std::panic::catch_unwind(|| {
        test_parser(
            s,
            Syntax::Typescript(TsSyntax {
                tsx: true,
                ..Default::default()
            }),
            |p| p.parse_typescript_module(),
        )
    });
    // The parsing should fail (panic in test_parser or return an error)
    assert!(
        result.is_err(),
        "Expected parsing to fail for <T>() => {{}} in TSX mode"
    );
}

/// Verify that `<T,>() => {}` is valid in TSX mode (workaround syntax)
#[test]
fn issue_10598_valid_tsx_syntax() {
    // `<T,>` with trailing comma is unambiguous and should parse successfully
    let s = "const t = <T,>() => { test; };";
    test_parser(
        s,
        Syntax::Typescript(TsSyntax {
            tsx: true,
            ..Default::default()
        }),
        |p| p.parse_typescript_module(),
    );
}

/// Verify that `<T extends unknown>() => {}` is valid in TSX mode
#[test]
fn issue_10598_valid_tsx_syntax_with_constraint() {
    // `<T extends unknown>` is unambiguous and should parse successfully
    let s = "const t = <T extends unknown>() => { test; };";
    test_parser(
        s,
        Syntax::Typescript(TsSyntax {
            tsx: true,
            ..Default::default()
        }),
        |p| p.parse_typescript_module(),
    );
}

/// Verify that `<T>() => {}` is still valid in non-TSX TypeScript mode
#[test]
fn issue_10598_valid_non_tsx() {
    // In regular .ts mode (not TSX), `<T>() => {}` should work
    let s = "const t = <T>() => { test; };";
    test_parser(
        s,
        Syntax::Typescript(TsSyntax {
            tsx: false,
            ..Default::default()
        }),
        |p| p.parse_typescript_module(),
    );
}

#[test]
fn this_parameters_are_split_from_params_during_recovery() {
    test_parser(
        "function valid(this: Context) {}
function optional(this?: Context) {}
function initialized(this = value) {}
function optionalInitialized(this?: Context = value) {}
function nestedObject({ this = value }) {}
function nestedArray([this = value]) {}
function misplaced(value: unknown, this: Context, this: OtherContext) {}
function misplacedInitialized(value: unknown, this = fallback) {}
class Accessors {
    constructor(this = fallback) {}
    get value(this?: Context) {
        return fallback;
    }
    set value(this?: Context, value: number) {}
}
const object = {
    get value(this?: Context) {
        return fallback;
    },
    set value(this?: Context, value: number) {}
};",
        Syntax::Typescript(TsSyntax::default()),
        |p| {
            let module = p.parse_typescript_module()?;

            let errors = p.take_errors();
            assert_eq!(
                errors
                    .iter()
                    .filter(|error| matches!(
                        error.kind(),
                        SyntaxError::Expected(expected, got)
                            if expected == "," && got == "?"
                    ))
                    .count(),
                6,
                "errors: {errors:#?}"
            );
            assert_eq!(
                errors
                    .iter()
                    .filter(|error| matches!(
                        error.kind(),
                        SyntaxError::Expected(expected, got)
                            if expected == "," && got == "="
                    ))
                    .count(),
                3,
                "errors: {errors:#?}"
            );
            assert_eq!(
                errors
                    .iter()
                    .filter(|error| matches!(error.kind(), SyntaxError::TS2680))
                    .count(),
                3,
                "errors: {errors:#?}"
            );
            assert!(
                errors
                    .iter()
                    .all(|error| !matches!(error.kind(), SyntaxError::TS1015)),
                "errors: {errors:#?}"
            );
            assert_eq!(
                errors
                    .iter()
                    .filter(|error| matches!(error.kind(), SyntaxError::GetterParam))
                    .count(),
                0,
                "errors: {errors:#?}"
            );
            assert_eq!(
                errors
                    .iter()
                    .filter(|error| matches!(error.kind(), SyntaxError::SetterParam))
                    .count(),
                0,
                "errors: {errors:#?}"
            );

            let ModuleItem::Stmt(Stmt::Decl(Decl::Fn(valid))) = &module.body[0] else {
                panic!("expected a function declaration")
            };
            assert!(valid.function.this_param.is_some());

            let ModuleItem::Stmt(Stmt::Decl(Decl::Fn(optional))) = &module.body[1] else {
                panic!("expected a function declaration")
            };
            assert!(optional.function.this_param.is_some());
            assert!(optional.function.params.is_empty());

            let ModuleItem::Stmt(Stmt::Decl(Decl::Fn(initialized))) = &module.body[2] else {
                panic!("expected a function declaration")
            };
            assert!(initialized.function.this_param.is_some());
            assert!(initialized.function.params.is_empty());

            let ModuleItem::Stmt(Stmt::Decl(Decl::Fn(optional_initialized))) = &module.body[3]
            else {
                panic!("expected a function declaration")
            };
            assert!(optional_initialized.function.this_param.is_some());
            assert!(optional_initialized.function.params.is_empty());

            Ok(module)
        },
    );
}

#[test]
fn type_signature_this_initializer_error() {
    test_parser(
        "type Signature = (this = fallback) => void;",
        Syntax::Typescript(TsSyntax::default()),
        |p| {
            p.parse_typescript_module()
                .expect_err("a function type parameter cannot have an initializer");

            let errors = p.take_errors();
            assert!(
                errors.iter().any(|error| matches!(
                    error.kind(),
                    SyntaxError::Expected(expected, got)
                        if expected == "," && got == "="
                )),
                "errors: {errors:#?}"
            );

            Ok(())
        },
    );
}

#[test]
fn issue_2853_1() {
    test_parser("const a = \"\\0a\";", Default::default(), |p| {
        let program = p.parse_program()?;

        let errors = p.take_errors();
        assert_eq!(errors, Vec::new());
        assert_eq!(errors, Vec::new());

        Ok(program)
    });
}

#[test]
fn issue_2853_2() {
    test_parser("const a = \"\u{0000}a\";", Default::default(), |p| {
        let program = p.parse_program()?;

        let errors = p.take_errors();
        assert_eq!(errors, Vec::new());

        Ok(program)
    });
}

#[test]
fn illegal_language_mode_directive1() {
    test_parser(
        r#"function f(a = 0) { "use strict"; }"#,
        Default::default(),
        |p| {
            let program = p.parse_program()?;

            let errors = p.take_errors();
            assert_eq!(
                errors,
                vec![Error::new(
                    Span {
                        lo: BytePos(21),
                        hi: BytePos(34),
                    },
                    SyntaxError::IllegalLanguageModeDirective
                )]
            );

            Ok(program)
        },
    );
}

#[test]
fn illegal_language_mode_directive2() {
    test_parser(
        r#"let f = (a = 0) => { "use strict"; }"#,
        Default::default(),
        |p| {
            let program = p.parse_program()?;

            let errors = p.take_errors();
            assert_eq!(
                errors,
                vec![Error::new(
                    Span {
                        lo: BytePos(22),
                        hi: BytePos(35),
                    },
                    SyntaxError::IllegalLanguageModeDirective
                )]
            );

            Ok(program)
        },
    );
}

#[test]
fn parse_non_strict_for_loop() {
    script("for (var v1 = 1 in v3) {}");
}

#[test]
fn parse_program_take_script_module_errors() {
    test_parser(r#"077;"#, Default::default(), |p| {
        let program = p.parse_program()?;

        assert_eq!(p.take_errors(), vec![]);
        // will contain the script's potential module errors
        assert_eq!(
            p.take_script_module_errors(),
            vec![Error::new(
                Span {
                    lo: BytePos(1),
                    hi: BytePos(4),
                },
                SyntaxError::LegacyOctal
            )]
        );

        Ok(program)
    });
}

fn syntax() -> Syntax {
    Syntax::Es(EsSyntax {
        allow_super_outside_method: true,
        ..Default::default()
    })
}

fn lhs(s: &'static str) -> Box<Expr> {
    test_parser(s, syntax(), |p| p.parse_lhs_expr())
}

fn new_expr(s: &'static str) -> Box<Expr> {
    test_parser(s, syntax(), |p| p.parse_new_expr())
}

fn member_expr(s: &'static str) -> Box<Expr> {
    test_parser(s, syntax(), |p| p.parse_member_expr())
}

fn expr(s: &'static str) -> Box<Expr> {
    test_parser(s, syntax(), |p| {
        p.parse_stmt().map(|stmt| match stmt {
            Stmt::Expr(expr) => expr.expr,
            _ => unreachable!(),
        })
    })
}
fn regex_expr() -> Box<Expr> {
    AssignExpr {
        span: DUMMY_SP,
        left: Ident::new_no_ctxt(atom!("re"), DUMMY_SP).into(),
        op: AssignOp::Assign,
        right: Box::new(
            Lit::Regex(Regex {
                span: DUMMY_SP,
                exp: atom!("w+"),
                flags: atom!(""),
            })
            .into(),
        ),
    }
    .into()
}

fn bin(s: &'static str) -> Box<Expr> {
    test_parser(s, Syntax::default(), |p| p.parse_bin_expr())
}

#[test]
fn simple() {
    assert_eq_ignore_span!(
        bin("5 + 4 * 7"),
        Box::new(Expr::Bin(BinExpr {
            span: DUMMY_SP,
            op: op!(bin, "+"),
            left: bin("5"),
            right: bin("4 * 7"),
        }))
    );
}

#[test]
fn same_prec() {
    assert_eq_ignore_span!(
        bin("5 + 4 + 7"),
        Box::new(Expr::Bin(BinExpr {
            span: DUMMY_SP,
            op: op!(bin, "+"),
            left: bin("5 + 4"),
            right: bin("7"),
        }))
    );
}

#[test]
fn regex_single_line_comment() {
    assert_eq_ignore_span!(
        expr(
            r#"re = // ...
            /w+/"#
        ),
        regex_expr()
    )
}

#[test]
fn regex_multi_line_comment() {
    assert_eq_ignore_span!(expr(r#"re = /* ... *//w+/"#), regex_expr())
}
#[test]
fn regex_multi_line_comment_with_lines() {
    assert_eq_ignore_span!(
        expr(
            r#"re =
            /*
             ...
             */
             /w+/"#
        ),
        regex_expr()
    )
}

#[test]
fn arrow_assign() {
    assert_eq_ignore_span!(
        expr("a = b => false"),
        Box::new(Expr::Assign(AssignExpr {
            span: DUMMY_SP,
            left: Ident::new_no_ctxt(atom!("a"), DUMMY_SP).into(),
            op: op!("="),
            right: expr("b => false"),
        }))
    );
}

#[test]
fn async_call() {
    assert_eq_ignore_span!(
        expr("async()"),
        Box::new(Expr::Call(CallExpr {
            span: DUMMY_SP,
            callee: Callee::Expr(expr("async")),
            args: Vec::new(),
            ..Default::default()
        }))
    );
}

#[test]
fn async_arrow() {
    assert_eq_ignore_span!(
        expr("async () => foo"),
        Box::new(Expr::Arrow(ArrowExpr {
            span: DUMMY_SP,
            is_async: true,
            is_generator: false,
            params: Vec::new(),
            body: Box::new(ArrowFunctionBody::Expr(expr("foo"))),
            ..Default::default()
        }))
    );
}

#[test]
fn object_rest_pat() {
    assert_eq_ignore_span!(
        expr("({ ...a34 }) => {}"),
        Box::new(Expr::Arrow(ArrowExpr {
            span: DUMMY_SP,
            is_async: false,
            is_generator: false,
            params: vec![Pat::Object(ObjectPat {
                span: DUMMY_SP,
                optional: false,
                props: vec![ObjectPatProp::Rest(RestPat {
                    span: DUMMY_SP,
                    dot3_token: DUMMY_SP,
                    arg: Box::new(Pat::Ident(
                        Ident::new_no_ctxt(atom!("a34"), DUMMY_SP).into()
                    )),
                    type_ann: None,
                })],
                type_ann: None
            })],
            body: Box::new(ArrowFunctionBody::FunctionBody(FunctionBody {
                span: DUMMY_SP,
                stmts: Vec::new(),
            })),
            ..Default::default()
        }))
    );
}

#[test]
fn object_spread() {
    assert_eq_ignore_span!(
        expr("foo = {a, ...bar, b}"),
        Box::new(Expr::Assign(AssignExpr {
            span: DUMMY_SP,
            left: Ident::new_no_ctxt(atom!("foo"), DUMMY_SP).into(),
            op: op!("="),
            right: Box::new(Expr::Object(ObjectLit {
                span: DUMMY_SP,
                props: vec![
                    PropOrSpread::Prop(Box::new(Ident::new_no_ctxt(atom!("a"), DUMMY_SP).into())),
                    PropOrSpread::Spread(SpreadElement {
                        dot3_token: DUMMY_SP,
                        expr: Box::new(Expr::Ident(Ident::new_no_ctxt(atom!("bar"), DUMMY_SP))),
                    }),
                    PropOrSpread::Prop(Box::new(Ident::new_no_ctxt(atom!("b"), DUMMY_SP).into())),
                ]
            }))
        }))
    );
}

#[test]
fn new_expr_should_not_eat_too_much() {
    assert_eq_ignore_span!(
        new_expr("new Date().toString()"),
        Box::new(Expr::Member(MemberExpr {
            span: DUMMY_SP,
            obj: member_expr("new Date()"),
            prop: MemberProp::Ident(IdentName::new(atom!("toString"), DUMMY_SP)),
        }))
    );
}
#[test]
fn lhs_expr_as_new_expr_prod() {
    assert_eq_ignore_span!(
        lhs("new Date.toString()"),
        Box::new(Expr::New(NewExpr {
            span: DUMMY_SP,
            callee: lhs("Date.toString"),
            args: Some(Vec::new()),
            ..Default::default()
        }))
    );
}

#[test]
fn lhs_expr_as_call() {
    assert_eq_ignore_span!(
        lhs("new Date.toString()()"),
        Box::new(Expr::Call(CallExpr {
            span: DUMMY_SP,
            callee: Callee::Expr(lhs("new Date.toString()")),
            args: Vec::new(),
            ..Default::default()
        }))
    )
}

#[test]
fn arrow_fn_no_args() {
    assert_eq_ignore_span!(
        expr("() => 1"),
        Box::new(Expr::Arrow(ArrowExpr {
            span: DUMMY_SP,
            is_async: false,
            is_generator: false,
            params: Vec::new(),
            body: Box::new(ArrowFunctionBody::Expr(expr("1"))),
            ..Default::default()
        }))
    );
}
#[test]
fn arrow_fn() {
    assert_eq_ignore_span!(
        expr("(a) => 1"),
        Box::new(Expr::Arrow(ArrowExpr {
            span: DUMMY_SP,
            is_async: false,
            is_generator: false,
            params: vec![Pat::Ident(Ident::new_no_ctxt(atom!("a"), DUMMY_SP).into())],
            body: Box::new(ArrowFunctionBody::Expr(expr("1"))),
            ..Default::default()
        }))
    );
}
#[test]
fn arrow_fn_rest() {
    assert_eq_ignore_span!(
        expr("(...a) => 1"),
        Box::new(Expr::Arrow(ArrowExpr {
            span: DUMMY_SP,
            is_async: false,
            is_generator: false,
            params: vec![Pat::Rest(RestPat {
                span: DUMMY_SP,
                dot3_token: DUMMY_SP,
                arg: Box::new(Pat::Ident(Ident::new_no_ctxt(atom!("a"), DUMMY_SP).into())),
                type_ann: None
            })],
            body: Box::new(ArrowFunctionBody::Expr(expr("1"))),

            ..Default::default()
        }))
    );
}
#[test]
fn arrow_fn_no_paren() {
    assert_eq_ignore_span!(
        expr("a => 1"),
        Box::new(Expr::Arrow(ArrowExpr {
            span: DUMMY_SP,
            params: vec![Pat::Ident(Ident::new_no_ctxt(atom!("a"), DUMMY_SP).into())],
            body: Box::new(ArrowFunctionBody::Expr(expr("1"))),
            ..Default::default()
        }))
    );
}

#[test]
fn new_no_paren() {
    assert_eq_ignore_span!(
        expr("new a"),
        Box::new(Expr::New(NewExpr {
            span: DUMMY_SP,
            callee: expr("a"),
            args: None,
            ..Default::default()
        }))
    );
}

#[test]
fn new_new_no_paren() {
    assert_eq_ignore_span!(
        expr("new new a"),
        Box::new(Expr::New(NewExpr {
            span: DUMMY_SP,
            callee: expr("new a"),
            args: None,
            ..Default::default()
        }))
    );
}

#[test]
fn array_lit() {
    assert_eq_ignore_span!(
        expr("[a,,,,, ...d,, e]"),
        Box::new(Expr::Array(ArrayLit {
            span: DUMMY_SP,
            elems: vec![
                Some(ExprOrSpread {
                    spread: None,
                    expr: Box::new(Expr::Ident(Ident::new_no_ctxt(atom!("a"), DUMMY_SP))),
                }),
                None,
                None,
                None,
                None,
                Some(ExprOrSpread {
                    spread: Some(DUMMY_SP),
                    expr: Box::new(Expr::Ident(Ident::new_no_ctxt(atom!("d"), DUMMY_SP))),
                }),
                None,
                Some(ExprOrSpread {
                    spread: None,
                    expr: Box::new(Expr::Ident(Ident::new_no_ctxt(atom!("e"), DUMMY_SP))),
                }),
            ]
        }))
    );
}

#[test]
fn max_integer() {
    assert_eq_ignore_span!(
        expr("1.7976931348623157e+308"),
        Box::new(Expr::Lit(Lit::Num(Number {
            span: DUMMY_SP,
            value: 1.797_693_134_862_315_7e308,
            raw: Some(atom!("1.7976931348623157e+308")),
        })))
    )
}

#[test]
fn iife() {
    assert_eq_ignore_span!(
        expr("(function(){})()"),
        Box::new(Expr::Call(CallExpr {
            span: DUMMY_SP,
            callee: Callee::Expr(expr("(function(){})")),
            args: Vec::new(),
            ..Default::default()
        }))
    )
}

#[test]
fn issue_319_1() {
    assert_eq_ignore_span!(
        expr("obj(({ async f() { await g(); } }));"),
        Box::new(Expr::Call(CallExpr {
            span: DUMMY_SP,
            callee: Callee::Expr(expr("obj")),
            args: vec![ExprOrSpread {
                spread: None,
                expr: expr("({ async f() { await g(); } })"),
            }],
            ..Default::default()
        }))
    );
}

#[test]
fn issue_328() {
    assert_eq_ignore_span!(
        test_parser("import('test')", Syntax::Es(Default::default()), |p| {
            p.parse_stmt()
        }),
        Stmt::Expr(ExprStmt {
            span: DUMMY_SP,
            expr: Box::new(Expr::Call(CallExpr {
                span: DUMMY_SP,
                callee: Callee::Import(Import {
                    span: DUMMY_SP,
                    phase: Default::default()
                }),
                args: vec![ExprOrSpread {
                    spread: None,
                    expr: Box::new(Expr::Lit(Lit::Str(Str {
                        span: DUMMY_SP,
                        value: atom!("test").into(),
                        raw: Some(atom!("'test'")),
                    }))),
                }],
                ..Default::default()
            }))
        })
    );
}

#[test]
fn issue_337() {
    test_parser(
        "const foo = 'bar' in bas ? 'beep' : 'boop';",
        Default::default(),
        |p| p.parse_module(),
    );
}

#[test]
fn issue_350() {
    assert_eq_ignore_span!(
        expr(
            r#""ok\
ok\
hehe.";"#,
        ),
        Box::new(Expr::Lit(Lit::Str(Str {
            span: DUMMY_SP,
            value: atom!("okokhehe.").into(),
            raw: Some(atom!("\"ok\\\nok\\\nhehe.\"")),
        })))
    );
}

#[test]
fn issue_380() {
    expr(
        " import('../foo/bar')
    .then(bar => {
        // bar should be {default: DEFAULT_EXPORTED_THING_IN_BAR} or at least what it is supposed \
         to be
    })
}",
    );
}

#[test]
fn issue_675() {
    expr("fn = function () { Object.setPrototypeOf(this, new.target.prototype); }");
}

#[test]
fn super_expr() {
    assert_eq_ignore_span!(
        expr("super.foo();"),
        Box::new(Expr::Call(CallExpr {
            span: DUMMY_SP,
            callee: Callee::Expr(Box::new(Expr::SuperProp(SuperPropExpr {
                span: DUMMY_SP,
                obj: Super { span: DUMMY_SP },
                prop: SuperProp::Ident(IdentName {
                    span: DUMMY_SP,
                    sym: atom!("foo"),
                })
            }))),
            ..Default::default()
        }))
    );
}

#[test]
fn super_expr_computed() {
    assert_eq_ignore_span!(
        expr("super[a] ??= 123;"),
        Box::new(Expr::Assign(AssignExpr {
            span: DUMMY_SP,
            op: AssignOp::NullishAssign,
            left: SuperPropExpr {
                span: DUMMY_SP,
                obj: Super { span: DUMMY_SP },
                prop: SuperProp::Computed(ComputedPropName {
                    span: DUMMY_SP,
                    expr: Box::new(Expr::Ident(Ident {
                        span: DUMMY_SP,
                        sym: atom!("a"),
                        ..Default::default()
                    })),
                })
            }
            .into(),
            right: Box::new(Expr::Lit(Lit::Num(Number {
                span: DUMMY_SP,
                value: 123f64,
                raw: Some(atom!("123")),
            })))
        }))
    );
}

#[test]
fn issue_3672_1() {
    test_parser(
        "report({
    fix: fixable ? null : (): RuleFix => {},
});",
        Syntax::Typescript(Default::default()),
        |p| p.parse_module(),
    );
}

#[test]
fn issue_3672_2() {
    test_parser(
        "f(a ? (): void => { } : (): void => { })",
        Syntax::Typescript(Default::default()),
        |p| p.parse_module(),
    );
}

#[test]
fn issue_5947() {
    test_parser(
        "[a as number, b as number, c as string] = [1, 2, '3']",
        Syntax::Typescript(Default::default()),
        |p| p.parse_module(),
    );
}

#[test]
fn issue_6781() {
    let cm = SourceMap::default();
    let fm = cm.new_source_file(FileName::Anon.into(), "import.meta.env".to_string());
    let mut errors = Vec::new();
    let expr = parse_file_as_expr(
        &fm,
        Default::default(),
        Default::default(),
        None,
        &mut errors,
    );
    assert!(expr.is_ok());
    assert!(errors.is_empty());
}

#[bench]
fn bench_new_expr_ts(b: &mut Bencher) {
    bench_parser(
        b,
        "new Foo()",
        Syntax::Typescript(Default::default()),
        |p| {
            black_box(p.parse_expr()?);
            Ok(())
        },
    );
}

#[bench]
fn bench_new_expr_es(b: &mut Bencher) {
    bench_parser(b, "new Foo()", Syntax::Es(Default::default()), |p| {
        black_box(p.parse_expr()?);
        Ok(())
    });
}

#[bench]
fn bench_member_expr_ts(b: &mut Bencher) {
    bench_parser(
        b,
        "a.b.c.d.e.f",
        Syntax::Typescript(Default::default()),
        |p| {
            black_box(p.parse_expr()?);
            Ok(())
        },
    );
}

#[bench]
fn bench_member_expr_es(b: &mut Bencher) {
    bench_parser(b, "a.b.c.d.e.f", Syntax::Es(Default::default()), |p| {
        black_box(p.parse_expr()?);
        Ok(())
    });
}

mod content_tag {
    use std::cell::RefCell;

    use swc_common::{BytePos, FileName, SourceMap, Span, Spanned};
    use swc_ecma_ast::{ClassMember, Decl, Expr, ModuleItem, Stmt};

    use crate::{
        error::{Error, SyntaxError},
        lexer::{ContentTagError, ContentTagParser, Lexer, OpenTag},
        parser::Parser,
        PResult, StringInput, Syntax,
    };

    fn ts() -> Syntax {
        Syntax::Typescript(Default::default())
    }

    /// Reads the given tags, and ends each one at the first closing tag.
    struct Tags(Vec<String>);

    impl Tags {
        fn new(tags: &[&str]) -> Self {
            Self(tags.iter().map(|tag| tag.to_string()).collect())
        }
    }

    impl ContentTagParser for Tags {
        fn tags(&self) -> &[String] {
            &self.0
        }
    }

    /// Ends each content tag at its last closing tag, and records what
    /// `find_end` was given.
    struct LastClosingTag {
        tags: Vec<String>,
        calls: RefCell<Vec<(String, OpenTag)>>,
    }

    impl LastClosingTag {
        fn new(tags: &[&str]) -> Self {
            Self {
                tags: tags.iter().map(|tag| tag.to_string()).collect(),
                calls: Default::default(),
            }
        }
    }

    impl ContentTagParser for LastClosingTag {
        fn tags(&self) -> &[String] {
            &self.tags
        }

        fn find_end(&self, source: &str, open: &OpenTag) -> Result<usize, ContentTagError> {
            self.calls
                .borrow_mut()
                .push((source.to_string(), open.clone()));
            match source.rfind(&format!("</{}>", open.name)) {
                Some(end) if end >= open.content_start => Ok(end),
                _ => Err(ContentTagError::new(open.content_start, "no closing tag")),
            }
        }
    }

    /// Reads `<template>`, and always returns the same result from
    /// `find_end`.
    struct Fixed {
        tags: Vec<String>,
        result: Result<usize, ContentTagError>,
    }

    impl Fixed {
        fn new(result: Result<usize, ContentTagError>) -> Self {
            Self {
                tags: vec!["template".into()],
                result,
            }
        }
    }

    impl ContentTagParser for Fixed {
        fn tags(&self) -> &[String] {
            &self.tags
        }

        fn find_end(&self, _: &str, _: &OpenTag) -> Result<usize, ContentTagError> {
            self.result.clone()
        }
    }

    /// Parses `src` with a content tag parser, and panics on any error.
    fn parse_with<T>(
        src: &'static str,
        parser: &dyn ContentTagParser,
        f: impl FnOnce(&mut Parser<Lexer>) -> PResult<T>,
    ) -> T {
        crate::with_test_sess(src, |handler, input| {
            let lexer =
                Lexer::new(ts(), Default::default(), input, None).with_content_tag_parser(parser);
            let mut p = Parser::new_from(lexer);
            let ret = f(&mut p);
            let errors = p.take_errors();
            let had_errors = !errors.is_empty();
            for err in errors {
                err.into_diagnostic(handler).emit();
            }
            let ret = ret.map_err(|err| err.into_diagnostic(handler).emit())?;
            if had_errors {
                return Err(());
            }
            Ok(ret)
        })
        .unwrap_or_else(|output| panic!("failed to parse\n{src}\n{output}"))
    }

    /// Parses `src` as one expression and returns the content of the content
    /// tag.
    fn expression_contents(src: &'static str, parser: &dyn ContentTagParser) -> String {
        let expr = parse_with(src, parser, |p| p.parse_expr());
        match *expr {
            Expr::ContentTagExpression(tag) => tag.contents.value.to_string(),
            other => panic!("expected a content tag expression, got {other:?}"),
        }
    }

    /// Parses `src` as a module and returns the contents of its content tag
    /// expressions, in order.
    fn module_contents(src: &'static str, parser: &dyn ContentTagParser) -> Vec<String> {
        let module = parse_with(src, parser, |p| p.parse_module());
        let mut contents = vec![];
        for item in module.body {
            if let ModuleItem::Stmt(Stmt::Decl(Decl::Var(var))) = item {
                for decl in var.decls {
                    if let Some(Expr::ContentTagExpression(tag)) = decl.init.as_deref() {
                        contents.push(tag.contents.value.to_string());
                    }
                }
            }
        }
        contents
    }

    /// Parses `src` as one expression and returns the error. The file starts
    /// at byte position 1, as it does in a fresh source map.
    fn parse_error(src: &str, parser: Option<&dyn ContentTagParser>) -> Error {
        let cm = SourceMap::default();
        let fm = cm.new_source_file(FileName::Anon.into(), src.to_string());
        let mut lexer = Lexer::new(ts(), Default::default(), StringInput::from(&*fm), None);
        if let Some(parser) = parser {
            lexer = lexer.with_content_tag_parser(parser);
        }
        match Parser::new_from(lexer).parse_expr() {
            Ok(expr) => panic!("expected a parse error, got {expr:?}"),
            Err(err) => err,
        }
    }

    fn content_tag_class_member(m: &swc_ecma_ast::Module) -> String {
        let class = match &m.body[0] {
            ModuleItem::Stmt(Stmt::Decl(Decl::Class(c))) => &c.class,
            other => panic!("expected a class declaration, got {other:?}"),
        };
        match &class.body[0] {
            ClassMember::ContentTagMember(tag) => tag.contents.value.to_string(),
            other => panic!("expected a content tag member, got {other:?}"),
        }
    }

    mod tags {
        use super::*;

        #[test]
        fn plain_template() {
            assert_eq!(
                expression_contents("<template>hi</template>", &Tags::new(&["template"])),
                "hi"
            );
        }

        #[test]
        fn custom_tag_name() {
            assert_eq!(
                expression_contents("<jsx>hi</jsx>", &Tags::new(&["jsx"])),
                "hi"
            );
        }

        #[test]
        fn several_tag_names() {
            assert_eq!(
                module_contents(
                    "let a = <template>x</template>;\nlet b = <style>y</style>;",
                    &Tags::new(&["template", "style"])
                ),
                vec!["x", "y"]
            );
        }

        #[test]
        fn each_tag_is_closed_by_its_own_name() {
            assert_eq!(
                expression_contents(
                    "<template>a</style>b</template>",
                    &Tags::new(&["template", "style"])
                ),
                "a</style>b"
            );
        }

        #[test]
        fn names_that_are_not_listed_are_not_content_tags() {
            assert!(!matches!(
                parse_error("<template>hi</template>", Some(&Tags::new(&["jsx"]))).kind(),
                SyntaxError::ContentTag(_)
            ));
        }

        #[test]
        fn longer_names_are_not_content_tags() {
            assert!(!matches!(
                parse_error("<templates>hi</templates>", Some(&Tags::new(&["template"]))).kind(),
                SyntaxError::ContentTag(_)
            ));
        }

        #[test]
        fn no_content_tags_without_a_parser() {
            assert!(!matches!(
                parse_error("<template>hi</template>", None).kind(),
                SyntaxError::ContentTag(_)
            ));
        }
    }

    mod default_end {
        use super::*;

        #[test]
        fn ends_at_the_first_closing_tag() {
            assert_eq!(
                expression_contents(
                    "<template><template>a</template>b</template>",
                    &Tags::new(&["template"])
                ),
                "<template>a"
            );
        }

        #[test]
        fn content_may_contain_other_tags() {
            assert_eq!(
                expression_contents("<jsx><template>a</template></jsx>", &Tags::new(&["jsx"])),
                "<template>a</template>"
            );
        }

        #[test]
        fn multibyte_content() {
            assert_eq!(
                expression_contents("<template>💩ü</template>", &Tags::new(&["template"])),
                "💩ü"
            );
        }

        #[test]
        fn missing_closing_tag() {
            let err = parse_error("<template>hi", Some(&Tags::new(&["template"])));
            assert_eq!(
                err.kind(),
                &SyntaxError::ContentTagNotClosed(
                    "The closing `</template>` tag is missing".into()
                )
            );
            // On the opening tag. The file starts at byte position 1.
            assert_eq!(err.span(), Span::new(BytePos(1), BytePos(11)));
        }

        #[test]
        fn missing_closing_tag_in_a_class_body() {
            let cm = SourceMap::default();
            let src = "class A {\n  <template>hi\n}";
            let fm = cm.new_source_file(FileName::Anon.into(), src.to_string());
            let tags = Tags::new(&["template"]);
            let lexer = Lexer::new(ts(), Default::default(), StringInput::from(&*fm), None)
                .with_content_tag_parser(&tags);
            let err = Parser::new_from(lexer).parse_module().unwrap_err();
            assert_eq!(
                err.kind(),
                &SyntaxError::ContentTagNotClosed(
                    "The closing `</template>` tag is missing".into()
                )
            );
            // On the opening tag. The file starts at byte position 1.
            assert_eq!(err.span(), Span::new(BytePos(13), BytePos(23)));
        }

        #[test]
        fn in_a_class_body() {
            let m = parse_with(
                "class Modal {\n  <template>\n    <dialog open>After</dialog>\n  </template>\n}",
                &Tags::new(&["template"]),
                |p| p.parse_module(),
            );
            assert_eq!(
                content_tag_class_member(&m),
                "\n    <dialog open>After</dialog>\n  "
            );
        }
    }

    mod find_end {
        use super::*;

        #[test]
        fn decides_where_the_content_ends() {
            assert_eq!(
                expression_contents(
                    "<template><template>a</template>b</template>",
                    &LastClosingTag::new(&["template"])
                ),
                "<template>a</template>b"
            );
        }

        #[test]
        fn is_given_the_whole_source_and_the_open_tag() {
            let parser = LastClosingTag::new(&["jsx"]);
            parse_with("let x = <jsx>a</jsx>;", &parser, |p| p.parse_module());
            assert_eq!(
                parser.calls.into_inner(),
                vec![(
                    "let x = <jsx>a</jsx>;".to_string(),
                    OpenTag::new("jsx", 8, 13)
                )]
            );
        }

        #[test]
        fn is_called_once_for_each_content_tag() {
            // The parser reads the arguments of a call twice, because they
            // could be the parameters of an arrow function.
            let parser = LastClosingTag::new(&["jsx", "tsx"]);
            parse_with("f(<jsx>a</jsx>, (<tsx>b</tsx>));", &parser, |p| {
                p.parse_module()
            });
            let calls: Vec<String> = parser
                .calls
                .into_inner()
                .into_iter()
                .map(|(_, open)| open.name)
                .collect();
            assert_eq!(calls, ["jsx", "tsx"]);
        }

        #[test]
        fn works_in_a_class_body() {
            let m = parse_with(
                "class A {\n  <template><template>a</template></template>\n}",
                &LastClosingTag::new(&["template"]),
                |p| p.parse_module(),
            );
            assert_eq!(content_tag_class_member(&m), "<template>a</template>");
        }

        #[test]
        fn multibyte_content() {
            assert_eq!(
                expression_contents(
                    "<template>💩</template>ü</template>",
                    &LastClosingTag::new(&["template"])
                ),
                "💩</template>ü"
            );
        }

        #[test]
        fn error_is_reported_at_its_offset() {
            let parser = Fixed::new(Err(ContentTagError::new(13, "This comment is not closed")));
            let err = parse_error("<template>ab {{!-- </template>", Some(&parser));
            assert_eq!(
                err.kind(),
                &SyntaxError::ContentTag("This comment is not closed".into())
            );
            // The file starts at byte position 1.
            assert_eq!(err.span().lo, BytePos(14));
        }

        #[test]
        fn end_must_be_a_closing_tag() {
            let parser = Fixed::new(Ok(11));
            assert_eq!(
                parse_error("<template>ab</template>", Some(&parser)).kind(),
                &SyntaxError::ContentEndIsNotClosingTag {
                    tag: "template".into()
                }
            );
        }

        #[test]
        fn end_must_not_be_before_the_content() {
            // Offset 1 is a closing tag inside the string, before the content.
            let parser = Fixed::new(Ok(1));
            assert_eq!(
                parse_error("\"</template>\", <template>ab</template>", Some(&parser)).kind(),
                &SyntaxError::ContentEndIsNotClosingTag {
                    tag: "template".into()
                }
            );
        }

        #[test]
        fn end_must_be_on_a_character_boundary() {
            let parser = Fixed::new(Ok(11));
            assert_eq!(
                parse_error("<template>💩</template>", Some(&parser)).kind(),
                &SyntaxError::ContentEndIsNotClosingTag {
                    tag: "template".into()
                }
            );
        }

        #[test]
        fn end_past_the_source_is_rejected() {
            let parser = Fixed::new(Ok(1000));
            assert_eq!(
                parse_error("<template>ab</template>", Some(&parser)).kind(),
                &SyntaxError::ContentEndIsNotClosingTag {
                    tag: "template".into()
                }
            );
        }
    }
}
