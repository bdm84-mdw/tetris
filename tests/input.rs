use tetris_p6::input::{Action, ParseError, parse_actions};

#[test]
fn readme_example() {
    use Action::*;
    assert_eq!(
        parse_actions("CCLEEEH").unwrap(),
        vec![
            RotateClockwise,
            RotateClockwise,
            Left,
            Nothing,
            Nothing,
            Nothing,
            HardDrop
        ]
    );
}

#[test]
fn invalid_character_is_reported_with_its_position() {
    assert_eq!(
        parse_actions("CCX"),
        Err(ParseError {
            found: 'X',
            position: 2
        })
    );
}

