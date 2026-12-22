use craft_anything_formats::swift_demangle::{Status, demangle};

fn dm(symbol: &str) -> String {
    let d = demangle(symbol);
    assert_eq!(d.status, Status::Demangled, "{symbol}: {:?}", d.reason);
    d.demangled.unwrap_or_default()
}

/// The `u` operator carries a trailing generic signature that attaches to its base type; the
/// demangler must pop the signature after the base type, so extension initialisers and methods
/// with a trailing signature decode. Symbols below come from the Swift 6.1.2 Linux toolchain
/// corpus; expected text from `swift-demangle`.
#[test]
fn trailing_generic_signature_attaches_to_base_type() {
    assert_eq!(dm("$sSBsEyxqd__cSBRd__lufC"), "(extension in Swift):Swift.BinaryFloatingPoint.init<A where A1: Swift.BinaryFloatingPoint>(A1) -> A");
    assert_eq!(
        dm("$sSBsE7exactlyxSgqd___tcSBRd__lufC"),
        "(extension in Swift):Swift.BinaryFloatingPoint.init<A where A1: Swift.BinaryFloatingPoint>(exactly: A1) -> A?"
    );
    assert_eq!(
        dm("$ss17FixedWidthIntegerPsEyxqd__cSBRd__lufC"),
        "(extension in Swift):Swift.FixedWidthInteger.init<A where A1: Swift.BinaryFloatingPoint>(A1) -> A"
    );
    assert_eq!(dm("$sSS7TestingE17describingForTestSSx_tclufC"), "(extension in Testing):Swift.String.init<A>(describingForTest: A) -> Swift.String");
    assert_eq!(
        dm("$ss17FixedWidthIntegerPsE8clampingxqd___tcSzRd__lufC"),
        "(extension in Swift):Swift.FixedWidthInteger.init<A where A1: Swift.BinaryInteger>(clamping: A1) -> A"
    );
    assert_eq!(
        dm("$ss17FixedWidthIntegerPsE7exactlyxSgqd___tcSBRd__lufC"),
        "(extension in Swift):Swift.FixedWidthInteger.init<A where A1: Swift.BinaryFloatingPoint>(exactly: A1) -> A?"
    );
    assert_eq!(
        dm("$ss17FixedWidthIntegerPsE_5radixxSgqd___SitcSyRd__lufC"),
        "(extension in Swift):Swift.FixedWidthInteger.init<A where A1: Swift.StringProtocol>(_: A1, radix: Swift.Int) -> A?"
    );
}

/// Malformed operands that lack a real base type are still rejected.
#[test]
fn malformed_trailing_generic_signature_symbols_are_invalid() {
    for symbol in ["$sEyxqd__cSBRd__lufC", "$su"] {
        assert_eq!(demangle(symbol).status, Status::Invalid, "{symbol}");
    }
}
