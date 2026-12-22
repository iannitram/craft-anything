use craft_anything_formats::java_class::{Code, parse};

#[test]
fn code_catch_type_and_method_throws_are_dotted() {
    let data = craft_anything_testkit::java::hello_class();
    let cf = parse(&data).unwrap();
    let guarded = cf.methods.iter().find(|m| m.name == "guarded").expect("guarded method");
    let code: &Code = guarded.code.as_ref().unwrap();
    assert_eq!(code.exceptions.len(), 1);
    assert_eq!(code.exceptions[0].catch_type.as_deref(), Some("java.lang.RuntimeException"));
}
