//! 手順のガイド(egui 非依存)。宣言された手順を、実行済み・次・未着手・使えないに分ける。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Done,
    Next,
    Todo,
}

/// 各手順の状態。最初の未実行が「次」
pub fn progress(steps: &[String], done: &dyn Fn(&str) -> bool) -> Vec<State> {
    let mut next_given = false;
    steps
        .iter()
        .map(|s| {
            if done(s) {
                State::Done
            } else if !next_given {
                next_given = true;
                State::Next
            } else {
                State::Todo
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_unfinished_step_is_next() {
        let steps: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        let st = progress(&steps, &|s| s == "a");
        assert_eq!(st, [State::Done, State::Next, State::Todo]);
        assert_eq!(progress(&steps, &|_| true), [State::Done; 3]);
    }
}
