use craft_anything_formats::swift_demangle::{Status, demangle};

fn dm(symbol: &str) -> String {
    let d = demangle(symbol);
    assert_eq!(d.status, Status::Demangled, "{symbol}: {:?}", d.reason);
    d.demangled.unwrap_or_default()
}

#[test]
fn member_conformance_requirements_print_with_colon() {
    assert_eq!(dm("$ss4SIMDPsSF6ScalarRpzrlE3sumADyF"), "(extension in Swift):Swift.SIMD< where A.Scalar: Swift.FloatingPoint>.sum() -> A.Scalar");
    assert_eq!(
        dm("$sSYsSHRzSH8RawValueSYRpzrlE04hashB0Sivg"),
        "(extension in Swift):Swift.RawRepresentable< where A: Swift.Hashable, A.Swift.RawRepresentable.RawValue: Swift.Hashable>.hashValue.getter : Swift.Int"
    );
}
