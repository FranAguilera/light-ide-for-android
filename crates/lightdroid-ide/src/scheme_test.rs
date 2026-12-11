use super::*;
use crate::fuzz::Rng;

const ONE: &str = r#"<scheme name="Night &amp; Day" version="142" parent_scheme="Darcula">
  <option name="FONT_SCALE" value="1.0" />
  <metaInfo>
    <property name="created">2024-11-27T12:19:02</property>
  </metaInfo>
  <option name="LINE_SPACING" value="1.4" />
  <option name="EDITOR_FONT_SIZE" value="16" />
  <option name="EDITOR_FONT_NAME" value="Monaco" />
  <!-- <option name="EDITOR_FONT_NAME" value="Courier" /> -->
  <colors>
    <option name="CARET_ROW_COLOR" value="2c313c" />
    <option name="SHORT" value="ff" />
    <option name="WITH_ALPHA" value="11223380" />
    <option name="EMPTY" value="" />
    <option name="WRONG" value="grey" />
  </colors>
  <attributes>
    <option name="TEXT">
      <value>
        <option name="FOREGROUND" value="abb2bf" />
        <option name="BACKGROUND" value="282c34" />
      </value>
    </option>
    <option name="KOTLIN_KEYWORD">
      <value>
        <option name="FOREGROUND" value="ac66d1" />
        <option name="FONT_TYPE" value="1" />
      </value>
    </option>
    <option name="DEFAULT_STATIC_METHOD">
      <value><option name="FOREGROUND" value="61afef" /></value>
    </option>
    <option name="KOTLIN_PACKAGE_FUNCTION_CALL" baseAttributes="DEFAULT_STATIC_METHOD" />
    <option name="A" baseAttributes="B" />
    <option name="B" baseAttributes="A" />
    <option name="KOTLIN_LABEL">
      <value />
    </option>
    <option name="LAST"><value><option name="FOREGROUND" value="010203"/></value></option>
  </attributes>
</scheme>"#;

fn rgb(v: u32) -> Option<Color32> {
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

#[test]
fn a_scheme_gives_its_name_font_and_colours() {
    let s = parse(ONE).unwrap();
    assert_eq!((s.name.as_str(), s.parent.as_str()), ("Night & Day", "Darcula"));
    assert_eq!((s.font.as_str(), s.line_spacing), ("Monaco", Some(1.4)));
    assert_eq!(s.plain("CARET_ROW_COLOR"), rgb(0x2c313c));
    assert_eq!(s.plain("SHORT"), rgb(0x0000ff), "leading zeros are left out of the file");
    assert_eq!(s.plain("WITH_ALPHA"), rgb(0x112233));
    assert_eq!((s.plain("EMPTY"), s.plain("WRONG"), s.plain("MISSING")), (None, None, None));
    assert_eq!((s.fg(&["TEXT"]), s.bg(&["TEXT"])), (rgb(0xabb2bf), rgb(0x282c34)));
    assert_eq!(s.fg(&["KOTLIN_KEYWORD"]), rgb(0xac66d1));
    assert_eq!(s.bg(&["KOTLIN_KEYWORD"]), None);
    assert_eq!(s.fg(&["LAST"]), rgb(0x010203));
}

#[test]
fn what_an_attribute_leaves_out_comes_from_its_base_or_the_next_name() {
    let s = parse(ONE).unwrap();
    assert_eq!(s.fg(&["KOTLIN_PACKAGE_FUNCTION_CALL"]), rgb(0x61afef));
    assert_eq!(s.fg(&["MISSING", "KOTLIN_LABEL", "KOTLIN_KEYWORD"]), rgb(0xac66d1));
    assert_eq!(s.fg(&[]), None);
    // Two that name each other end, with nothing.
    assert_eq!(s.fg(&["A"]), None);
    assert_eq!(s.fg(&["A", "TEXT"]), rgb(0xabb2bf));
}

#[test]
fn what_is_not_a_scheme_is_nothing() {
    for text in
        ["", "plain text", "<html><option name=\"TEXT\"/></html>", "<", "<<<>>>", "<!-- <scheme name=\"x\"> -->"]
    {
        assert!(parse(text).is_none(), "{text:?}");
    }
    // A scheme with nothing in it, or cut short, is still one.
    assert_eq!(parse("<scheme name=\"Bare\"/>").unwrap().name, "Bare");
    assert_eq!(parse("<scheme name='Cut'><colors><option name=\"A\" value=\"1").unwrap().name, "Cut");
    let cut = parse(&ONE[..ONE.find("KOTLIN_KEYWORD").unwrap()]).unwrap();
    assert_eq!(cut.fg(&["TEXT"]), rgb(0xabb2bf));
    // Options before the scheme starts are not its own.
    assert_eq!(parse("<option name=\"EDITOR_FONT_NAME\" value=\"X\"/><scheme name=\"S\"></scheme>").unwrap().font, "");
}

#[test]
fn any_text_is_read_without_trouble() {
    let pieces = [
        "<",
        ">",
        "/",
        "scheme",
        "option",
        "colors",
        "attributes",
        "value",
        " name=",
        "\"",
        "'",
        "TEXT",
        "FOREGROUND",
        " value=",
        "ff00ff",
        "<!--",
        "-->",
        "=",
        " ",
        "\n",
        "é",
        "&amp;",
        "baseAttributes=",
        "</option>",
        "<scheme name=\"s\">",
    ];
    let mut rng = Rng::new(0x1c15);
    for _ in 0..3000 {
        let text = rng.text(&pieces, 40);
        if let Some(s) = parse(&text) {
            let _ = (s.fg(&["TEXT", "FOREGROUND"]), s.bg(&["TEXT"]), s.plain("TEXT"));
        }
    }
    for cut in 0..ONE.len() {
        if ONE.is_char_boundary(cut) {
            let _ = parse(&ONE[..cut]);
        }
    }
}
