use craft_anything_formats::swift_demangle::{Status, demangle};

fn dm(symbol: &str) -> String {
    let d = demangle(symbol);
    assert_eq!(d.status, Status::Demangled, "{symbol}: {:?}", d.reason);
    d.demangled.unwrap_or_default()
}

#[test]
fn generic_specialization_serialized_q5_decode() {
    assert_eq!(dm("_$sSa5countSivgs5UInt8V_Tgq5"), "generic specialization <serialized, Swift.UInt8> of Swift.Array.count.getter : Swift.Int");
}

#[test]
fn generic_specialization_symbols_from_the_corpus_decode() {
    assert_eq!(dm("_$sSa5countSivgs5UInt8V_Tg5"), "generic specialization <Swift.UInt8> of Swift.Array.count.getter : Swift.Int");
    assert_eq!(dm("_$sSa15reserveCapacityyySiFSf_Tg5"), "generic specialization <Swift.Float> of Swift.Array.reserveCapacity(Swift.Int) -> ()");
    assert_eq!(dm("_$ss12_ArrayBufferV5countSivsSi_Tg5"), "generic specialization <Swift.Int> of Swift._ArrayBuffer.count.setter : Swift.Int");
}

/// `TB<n>` is the other specialization kind letter `swift-demangle` accepts where `Tg<n>` is
/// written; it prints the same text, for the same operand layout, so a construct the mangler
/// emitted as `TB` must read as the `Tg` spelling of the same symbol does.
#[test]
fn generic_specialization_b_kind_prints_like_the_g_kind() {
    for (b, g) in [
        ("_$s4main3fooyxxFSi_TB5", "_$s4main3fooyxxFSi_Tg5"),
        ("_$s4main3fooyxxFSd_TB5", "_$s4main3fooyxxFSd_Tg5"),
        ("_$sSa5countSivgs5UInt8V_TB5", "_$sSa5countSivgs5UInt8V_Tg5"),
        ("_$ss12_ArrayBufferV5countSivsSi_TB5", "_$ss12_ArrayBufferV5countSivsSi_Tg5"),
    ] {
        assert_eq!(dm(b), dm(g), "{b}");
    }
}

#[test]
fn generic_specialization_symbols_with_the_b_kind_from_the_corpus_decode() {
    assert_eq!(
        dm("_$s12_RegexParser13_ASTPrintablePAAE5_dumpSSyFAA3ASTV11AlternationV_TB5"),
        "generic specialization <_RegexParser.AST.Alternation> of (extension in _RegexParser):_RegexParser._ASTPrintable._dump() -> Swift.String"
    );
    assert_eq!(
        dm("_$s12_Backtracing12MemoryReaderPAAE11fetchString4fromSSSgs6UInt64V_tKFAA09MemserverbC0V_TB5"),
        "generic specialization <_Backtracing.MemserverMemoryReader> of (extension in _Backtracing):_Backtracing.MemoryReader.fetchString(from: Swift.UInt64) throws -> Swift.String?"
    );
    // The same symbol with the `Tm` merged-thunk prefix in front of it.
    assert_eq!(
        dm("_$s12_Backtracing12MemoryReaderPAAE11fetchString4fromSSSgs6UInt64V_tKFAA05LocalbC0V_TB5Tm"),
        "merged generic specialization <_Backtracing.LocalMemoryReader> of (extension in _Backtracing):_Backtracing.MemoryReader.fetchString(from: Swift.UInt64) throws -> Swift.String?"
    );
}

#[test]
fn malformed_generic_specialization_with_the_b_kind_is_invalid() {
    for symbol in ["_$sSa5countSivgs5UInt8V_TB", "_$sSa5countSivgs5UInt8V_TBx", "_$sSa5countSivg_TB5", "_$s4main3fooyyFSiN_TB5", "_$s4main3fooyxxFSiNSg_TB5"] {
        assert_eq!(demangle(symbol).status, Status::Invalid, "{symbol}");
    }
}

#[test]
fn constructed_generic_specialization_symbols_decode() {
    assert_eq!(dm("_$s4main3fooyxxFSi_Tg5"), "generic specialization <Swift.Int> of main.foo(A) -> A");
    assert_eq!(dm("_$s4main3fooyxxFSd_Tg5"), "generic specialization <Swift.Double> of main.foo(A) -> A");
}

#[test]
fn malformed_generic_specialization_is_invalid() {
    for symbol in ["_$sSa5countSivgs5UInt8V_Tg", "_$sSa5countSivgs5UInt8V_Tgx", "_$sSa5countSivg_Tg5", "_$s4main3fooyyFSiN_Tg5", "_$s4main3fooyxxFSiNSg_Tg5"] {
        assert_eq!(demangle(symbol).status, Status::Invalid, "{symbol}");
    }
}

#[test]
fn generic_specialization_multiple_type_arguments_decode() {
    assert_eq!(dm("_$sSDyq_SgxcisSS_ypTg5"), "generic specialization <Swift.String, Any> of Swift.Dictionary.subscript.setter : (A) -> B?");
    assert_eq!(
        dm("_$sSDyq_Sgxcis10Foundation14URLResourceKeyV_ypTg5"),
        "generic specialization <Foundation.URLResourceKey, Any> of Swift.Dictionary.subscript.setter : (A) -> B?"
    );
}

#[test]
fn generic_not_re_abstracted_specialization_g_kind_decodes() {
    assert_eq!(dm("_$s4main3fooyxxFSi_TG5"), "generic not re-abstracted specialization <Swift.Int> of main.foo(A) -> A");
    assert_eq!(dm("_$s4main3fooyxxFSi_TG5TA"), "partial apply forwarder for generic not re-abstracted specialization <Swift.Int> of main.foo(A) -> A");
}
