use craft_anything_formats::sqlite::{CellValue, SqliteDb};
use craft_anything_testkit::sqlite::{Val, table_db};

/// Rows written before `ALTER TABLE ... ADD COLUMN b NUMERIC DEFAULT -'9223372036854775808'` take
/// that default. SQLite reads the quoted magnitude 2**63 as a REAL, since it is past i64, and
/// negating a REAL keeps it REAL: -9.223372036854776e18, not the integer i64::MIN.
#[test]
fn a_quoted_magnitude_past_i64_negates_as_a_real() {
    let sql = "CREATE TABLE t (a INT, b NUMERIC DEFAULT -'9223372036854775808', c INT DEFAULT -'9223372036854775807')";
    let data = table_db(sql, &[(1, vec![Val::Int(1)])]);
    let page = SqliteDb::parse(&data).unwrap().read_rows(2, 0, 10);
    let values = page.rows[0].values.clone();
    let CellValue::Real(real) = values[1] else {
        panic!("the magnitude past i64 read as {:?}, not a REAL", values[1]);
    };
    assert_eq!(real, -9_223_372_036_854_775_808.0);
    // The largest magnitude that still reads as an INTEGER keeps its integer value.
    assert_eq!(values[2], CellValue::Int(-9_223_372_036_854_775_807));
}
