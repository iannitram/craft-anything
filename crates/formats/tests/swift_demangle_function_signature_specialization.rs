use craft_anything_formats::swift_demangle::{Status, demangle};

fn dm(symbol: &str) -> String {
    let d = demangle(symbol);
    assert_eq!(d.status, Status::Demangled, "{symbol}: {:?}", d.reason);
    d.demangled.unwrap_or_default()
}

// Symbols from the Swift 6.1.2 Linux toolchain libraries; expected text from `swift-demangle`.

/// `Tf` names a function signature specialization of the function before it. Each letter of the
/// list is one argument, numbered from zero, and `n` (not specialized) prints nothing.
#[test]
fn argument_specializations_decode() {
    assert_eq!(
        dm("_$sSS1poiyS2S_SStFZTf4nnd_n"),
        "function signature specialization <Arg[2] = Dead> of static Swift.String.+ infix(Swift.String, Swift.String) -> Swift.String"
    );
    assert_eq!(
        dm("_$sSS8_copyingyS2SFZTf4nd_n"),
        "function signature specialization <Arg[1] = Dead> of static Swift.String._copying(Swift.String) -> Swift.String"
    );
    assert_eq!(
        dm("_$ss15EmptyCollectionVyxSicisTf4ddn_n"),
        "function signature specialization <Arg[0] = Dead, Arg[1] = Dead> of Swift.EmptyCollection.subscript.setter : (Swift.Int) -> A"
    );
}

/// The letter after the `_` that ends the argument list is the return value's specialization.
#[test]
fn a_return_specialization_decodes() {
    assert_eq!(
        dm("_$sSsySsSnySS5IndexVGcigTf4nn_g"),
        "function signature specialization <Return = Owned To Guaranteed> of Swift.Substring.subscript.getter : (Swift.Range<Swift.String.Index>) -> Swift.Substring"
    );
}

/// An `X` after a specialization letter adds ` and Exploded` to it, and `q` before the kind digit
/// marks the specialization serialized.
#[test]
fn combined_and_serialized_specializations_decode() {
    assert_eq!(
        dm("_$s20_CompilerSwiftParser15SyntaxParseableP01_abD7BuilderE19stringInterpolationxAD0d6StringH0V_tcfC01_abD0010SourceFileD0V_Tg5Tf4gXd_n"),
        "function signature specialization <Arg[0] = Owned To Guaranteed and Exploded, Arg[1] = Dead> of generic specialization <_CompilerSwiftSyntax.SourceFileSyntax> of (extension in _CompilerSwiftSyntaxBuilder):_CompilerSwiftParser.SyntaxParseable.init(stringInterpolation: _CompilerSwiftSyntaxBuilder.SyntaxStringInterpolation) -> A"
    );
    assert_eq!(
        dm(
            "_$s20FoundationNetworking26URLAuthenticationChallengeC15protectionSpace18proposedCredential20previousFailureCount15failureResponse5error6senderAcA013URLProtectionF0C_AA13URLCredentialCSgSiAA11URLResponseCSgs5Error_pSgAA0cD6Sender_ptcfCTfq4nnnnnen_n"
        ),
        "function signature specialization <serialized, Arg[5] = Existential To Protocol Constrained Generic> of FoundationNetworking.URLAuthenticationChallenge.__allocating_init(protectionSpace: FoundationNetworking.URLProtectionSpace, proposedCredential: FoundationNetworking.URLCredential?, previousFailureCount: Swift.Int, failureResponse: FoundationNetworking.URLResponse?, error: Swift.Error?, sender: FoundationNetworking.URLAuthenticationChallengeSender) -> FoundationNetworking.URLAuthenticationChallenge"
    );
}

/// The specialized function can itself be a thunk, a merged symbol or another specialization.
#[test]
fn a_specialization_of_a_thunk_decodes() {
    assert_eq!(
        dm("_$s24CompilerSwiftBasicFormat0cD0C5visity0aB6Syntax05TokenF0VAGF08previousG21WillEndWithWhitespaceL_SbvgTf0snnn_nTm"),
        "merged function signature specialization <Arg[0] = Stack Promoted from Box> of getter of previousTokenWillEndWithWhitespace #1 : Swift.Bool in CompilerSwiftBasicFormat.BasicFormat.visit(CompilerSwiftSyntax.TokenSyntax) -> CompilerSwiftSyntax.TokenSyntax"
    );
    assert_eq!(
        dm(
            "_$s20FoundationEssentials8CalendarV18_weekdayComponents3for2in6anchorSayAA04DateE0VGSgSayAC14RecurrenceRuleV7WeekdayOG_AC9ComponentOAA0I0VtF05firstL0L_SivgTf0snn_nTf4nnx_n"
        ),
        "function signature specialization <Arg[2] = Exploded> of function signature specialization <Arg[0] = Stack Promoted from Box> of getter of firstWeekday #1 : Swift.Int in FoundationEssentials.Calendar._weekdayComponents(for: [FoundationEssentials.Calendar.RecurrenceRule.Weekday], in: FoundationEssentials.Calendar.Component, anchor: FoundationEssentials.Date) -> [FoundationEssentials.DateComponents]?"
    );
    assert_eq!(dm("_$s4main3fooyyFTf4nn_n"), "function signature specialization <> of main.foo() -> ()");
}

/// A local variable's accessor names the accessor before the name, as `swift-demangle` prints it,
/// while a member's accessor stays after the name.
#[test]
fn a_local_variables_accessor_prints_before_its_name() {
    assert_eq!(dm("_$s4main3fooyyF1xL_Sivg"), "getter of x #1 : Swift.Int in main.foo() -> ()");
    assert_eq!(dm("_$s4main1AV1xSivg"), "main.A.x.getter : Swift.Int");
    assert_eq!(dm("_$s4main3fooyyF1xL_SivgTf0n_n"), "function signature specialization <> of getter of x #1 : Swift.Int in main.foo() -> ()");
}

/// A missing kind digit, an unknown specialization letter, an `X` after a letter that has no
/// exploded form, a second return letter or a missing `_` are reported invalid, as
/// `swift-demangle` does.
#[test]
fn a_malformed_specialization_is_invalid() {
    for symbol in [
        "_$sSS1poiyS2S_SStFZTf_n",
        "_$sSS1poiyS2S_SStFZTfd_n",
        "_$sSS1poiyS2S_SStFZTf4a_n",
        "_$sSS1poiyS2S_SStFZTf4nX_n",
        "_$sSS1poiyS2S_SStFZTf4gXX_n",
        "_$sSS1poiyS2S_SStFZTf4nd_gg",
        "_$sSS1poiyS2S_SStFZTf11d_n",
        "_$sSS1poiyS2S_SStFZTf4nnd",
        "_$sSS1poiyS2S_SStFZTf4_",
    ] {
        assert_eq!(demangle(symbol).status, Status::Invalid, "{symbol}");
    }
}

/// The function a specialization is made of prints as `swift-demangle` prints it: a generic
/// signature that spells out no parameter count declares one parameter, so `merge` lists `A`
/// even though its requirements and parameters mention `B` too.
#[test]
fn a_specialized_generic_function_prints_its_signature() {
    assert_eq!(dm("_$s4main3fooyxx_q_tlF"), "main.foo<A>(A, B) -> A");
    assert_eq!(
        dm("_$s22_FoundationCollections17OrderedDictionaryV5merge_16uniquingKeysWithyqd__n_q_q__q_tKXEtKSTRd__x_q_t7ElementRtd__lFTf4gnn_n"),
        "function signature specialization <Arg[0] = Owned To Guaranteed> of _FoundationCollections.OrderedDictionary.merge<A where A1: Swift.Sequence, A1.Element == (A, B)>(_: __owned A1, uniquingKeysWith: (B, B) throws -> B) throws -> ()"
    );
}
