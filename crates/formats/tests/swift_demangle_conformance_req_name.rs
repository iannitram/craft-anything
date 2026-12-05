use craft_anything_formats::swift_demangle::{Status, demangle};

fn dm(symbol: &str) -> String {
    let d = demangle(symbol);
    assert_eq!(d.status, Status::Demangled, "{symbol}: {:?}", d.reason);
    d.demangled.unwrap_or_default()
}

/// A conformance requirement's right operand may be written as a plain name with its module
/// (`s13SignedNumeric`, `s16TextOutputStream`) instead of a standard-library protocol letter, and
/// still prints as a protocol. Symbols from the Swift 6.1.2 Linux toolchain libraries, expected
/// text from `swift-demangle` (Swift 6.1.2).
#[test]
fn a_conformance_requirement_takes_a_plain_protocol_name() {
    assert_eq!(dm("$ss3absyxxSLRzs13SignedNumericRzlF"), "Swift.abs<A where A: Swift.Comparable, A: Swift.SignedNumeric>(A) -> A");
    assert_eq!(dm("$sSJ5write2toyxz_ts16TextOutputStreamRzlF"), "Swift.Character.write<A where A: Swift.TextOutputStream>(to: inout A) -> ()");
    assert_eq!(
        dm("$sSUss17FixedWidthIntegerRzrlE3maxxvgZ"),
        "static (extension in Swift):Swift.UnsignedInteger< where A: Swift.FixedWidthInteger>.max.getter : A"
    );
}

/// A plain `l` signature declares one parameter at depth 0, so a parameter that only appears in
/// the function's own type is named where it is used (`B`) and not listed.
#[test]
fn a_plain_signature_lists_the_one_parameter_it_declares() {
    // `B` and `C` are parameters of the function's own type that the signature does not declare.
    assert_eq!(dm("$s3Foo3baryx_q_q0_tx_q_q0_tlF"), "Foo.bar<A>(A, B, C) -> (A, B, C)");
    assert_eq!(
        dm("$s7Testing5GraphV7forEachyyySayxG7keyPath_q_5valuet_tqd__YKXEqd__YKs5ErrorRd__lF"),
        "Testing.Graph.forEach<A where A1: Swift.Error>(((keyPath: [A], value: B)) throws(A1) -> ()) throws(A1) -> ()"
    );
}

/// A local variable's accessor is named before it and the containing function follows `in`; a
/// member's accessor follows the name.
#[test]
fn a_local_variable_accessor_is_named_before_the_variable() {
    assert_eq!(
        dm(
            "$s19CompilerSwiftParser0C0V39atFunctionDeclarationWithoutFuncKeyword33_32FF4926FE9AC14766AA6F79D8663D3DLLSbyF022nextTokenIsLeftParenOrT5AngleL_Sbvg"
        ),
        "getter of nextTokenIsLeftParenOrLeftAngle #1 : Swift.Bool in CompilerSwiftParser.Parser.(atFunctionDeclarationWithoutFuncKeyword in _32FF4926FE9AC14766AA6F79D8663D3D)() -> Swift.Bool"
    );
    assert_eq!(dm("$sSS5countSivg"), "Swift.String.count.getter : Swift.Int");
}
