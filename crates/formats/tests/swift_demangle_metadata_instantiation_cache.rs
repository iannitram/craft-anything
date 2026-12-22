use craft_anything_formats::swift_demangle::{Status, demangle};

fn dm(symbol: &str) -> String {
    let d = demangle(symbol);
    assert_eq!(d.status, Status::Demangled, "{symbol}: {:?}", d.reason);
    d.demangled.unwrap_or_default()
}

fn invalid(symbol: &str) {
    let d = demangle(symbol);
    assert_eq!(d.status, Status::Invalid, "{symbol} should be invalid, got {:?}", d.demangled);
}

// Metadata instantiation cache symbols (`MK`) whose generic type is a nested nominal type
// carrying its own generic arguments behind a leading `_` marker.
#[test]
fn nested_generic_metadata_instantiation_cache_decodes() {
    assert_eq!(dm("$sSD4KeysVyxq__GSlsMcMK"), "metadata instantiation cache for protocol conformance descriptor for [A : B].Keys : Swift.Collection in Swift");
    assert_eq!(
        dm("$sSh8IteratorVyx_GStsMcMK"),
        "metadata instantiation cache for protocol conformance descriptor for Swift.Set<A>.Iterator : Swift.IteratorProtocol in Swift"
    );
}

#[test]
fn malformed_generic_metadata_instantiation_cache_is_invalid() {
    invalid("$s4mainG");
    invalid("$s4mainVyx_GMcMK");
}
