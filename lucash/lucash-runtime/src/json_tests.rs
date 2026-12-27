use crate::{
    evaluate::{Names, evaluate},
    json,
    value::Value,
};

struct NoNames;

impl Names for NoNames {
    fn value_of(&self, _name: &str) -> Option<Value> {
        None
    }
}

fn nested() -> Value {
    Value::Array(vec![
        Value::Number(String::from("1")),
        Value::Text(String::from("a\"b\n")),
        Value::Boolean(true),
        Value::Null,
        Value::Record(vec![(
            String::from("ports"),
            Value::Array(vec![Value::Number(String::from("2.5"))]),
        )]),
    ])
}

#[test]
fn null_evaluates_to_the_null_value() {
    let expression = lucash_syntax::expression::parse("null").unwrap();
    assert_eq!(evaluate(&expression, &NoNames), Ok(Value::Null));
}

#[test]
fn null_gives_empty_text_and_a_bash_variable_without_a_value() {
    assert_eq!(Value::Null.word_text(), "");
    assert_eq!(Value::Null.kind(), "null");
    assert!(matches!(
        Value::Null.to_shell_value(),
        brush_core::ShellValue::Unset(brush_core::variables::ShellValueUnsetType::Untyped)
    ));
}

#[test]
fn a_tagged_variable_without_a_value_reads_as_null() {
    let unset = brush_core::ShellValue::Unset(brush_core::variables::ShellValueUnsetType::Untyped);

    assert_eq!(
        crate::tags::read(Some("none:number[] | null"), &unset),
        Some(Value::Null)
    );
    assert_eq!(crate::tags::read(None, &unset), None);
}

#[test]
fn a_tagged_variable_without_a_value_reads_as_null_only_when_its_type_takes_null() {
    let unset = brush_core::ShellValue::Unset(brush_core::variables::ShellValueUnsetType::Untyped);

    assert_eq!(crate::tags::read(Some("name:string"), &unset), None);
    assert_eq!(crate::tags::read(Some("ports:number[]"), &unset), None);
    assert_eq!(
        crate::tags::read(Some("port:number | null"), &unset),
        Some(Value::Null)
    );
    assert_eq!(
        crate::tags::read(Some("anything:any"), &unset),
        Some(Value::Null)
    );
    assert_eq!(
        crate::tags::read(Some("none=null"), &unset),
        Some(Value::Null)
    );
}

#[test]
fn an_empty_array_stays_an_array_when_null_comes_first_in_the_union() {
    let empty = Value::Array(Vec::new());
    let null_first = lucash_syntax::types::parse("null | number[]").unwrap();
    let only_null = lucash_syntax::types::parse("null").unwrap();

    assert_eq!(
        crate::conversion::from_shell(&null_first, &empty),
        Some(empty.clone())
    );
    assert_eq!(crate::conversion::from_shell(&only_null, &empty), None);
    assert_eq!(
        crate::tags::read(Some("none:null"), &empty.to_shell_value()),
        Some(empty)
    );
}

#[test]
fn json_text_becomes_a_value_with_the_same_shape() {
    assert_eq!(
        json::parse(r#"[1, "a\"b\n", true, null, {"ports": [2.5]}]"#),
        Ok(nested())
    );
}

#[test]
fn a_value_becomes_json_text() {
    assert_eq!(
        json::text(&nested()),
        r#"[1,"a\"b\n",true,null,{"ports":[2.5]}]"#
    );
}

#[test]
fn json_text_escapes_control_characters() {
    assert_eq!(
        json::text(&Value::Text(String::from("tab\there\u{1}"))),
        r#""tab\there\u0001""#
    );
}

#[test]
fn text_that_is_not_json_is_an_error() {
    assert!(json::parse("[1,").is_err());
}

#[test]
fn a_number_that_is_not_a_json_number_becomes_a_json_string() {
    assert_eq!(json::text(&Value::Number(String::from("007"))), "\"007\"");
    assert_eq!(json::text(&Value::Number(String::from("+5"))), "\"+5\"");
    assert_eq!(json::text(&Value::Number(String::from("-2.5"))), "-2.5");
    assert_eq!(json::text(&Value::Number(String::from("0.5"))), "0.5");
    assert_eq!(json::text(&Value::Number(String::from("1e3"))), "1e3");
    assert_eq!(json::text(&Value::Number(String::from("1."))), "\"1.\"");
}
