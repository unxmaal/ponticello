use ponticello_sync::names::clean;

#[test]
fn plain_text_stays() {
    assert_eq!(clean("Song 2", 255), "Song 2");
}

#[test]
fn forbidden_characters_become_underscores() {
    assert_eq!(clean(r#"a/b\c:d*e?f"g<h>i|j"#, 255), "a_b_c_d_e_f_g_h_i_j");
}

#[test]
fn control_characters_become_underscores() {
    assert_eq!(clean("a\nb", 255), "a_b");
}

#[test]
fn dots_and_spaces_at_the_ends_go() {
    assert_eq!(clean(" ..a. ", 255), "a");
}

#[test]
fn empty_becomes_unknown() {
    assert_eq!(clean("", 255), "Unknown");
    assert_eq!(clean("...", 255), "Unknown");
    assert_eq!(clean("/", 255), "_");
}

#[test]
fn reserved_names_get_an_underscore() {
    assert_eq!(clean("CON", 255), "CON_");
    assert_eq!(clean("nul", 255), "nul_");
    assert_eq!(clean("Com1", 255), "Com1_");
    assert_eq!(clean("Console", 255), "Console");
}

#[test]
fn reserved_names_with_a_dot_too() {
    assert_eq!(clean("aux.x", 255), "aux_.x");
}

#[test]
fn accents_are_composed() {
    assert_eq!(clean("e\u{0301}", 255), "\u{e9}");
}

#[test]
fn long_text_is_cut_between_characters() {
    let input = "\u{e9}".repeat(100);
    assert_eq!(clean(&input, 101), "\u{e9}".repeat(50));
}

#[test]
fn a_cut_leaves_no_space_at_the_end() {
    assert_eq!(clean("ab cd", 3), "ab");
}
