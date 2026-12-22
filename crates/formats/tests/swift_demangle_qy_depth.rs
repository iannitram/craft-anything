use craft_anything_formats::swift_demangle::{Status, demangle};

fn dm(symbol: &str) -> String {
    let d = demangle(symbol);
    assert_eq!(d.status, Status::Demangled, "{symbol}: {:?}", d.reason);
    d.demangled.unwrap_or_default()
}

#[test]
fn qy_with_nested_generic_parameter_index_decodes() {
    assert_eq!(
        dm("_$s19CompilerSwiftSyntax0C10CollectionPAAE1poiyxqd___xtSmRd__7ElementQyd__AERtzlFZ"),
        "static (extension in CompilerSwiftSyntax):CompilerSwiftSyntax.SyntaxCollection.+ infix<A where A1: Swift.RangeReplaceableCollection, A.Element == A1.Element>(A1, A) -> A"
    );
}
