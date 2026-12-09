#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

use crate::{
    cf_types::{CfRuleInput, Cfvo, ColorScaleThreshold},
    test::user_model::util::new_empty_user_model,
    types::Color,
    user_model::history::{decode_queue, encode_queue, Diff, DiffType, QueueDiffs},
    UserModel,
};

fn scale() -> CfRuleInput {
    CfRuleInput::ColorScale {
        thresholds: vec![
            ColorScaleThreshold {
                cfvo: Cfvo::Min,
                color: Color::Rgb("#FF0000".to_string()),
            },
            ColorScaleThreshold {
                cfvo: Cfvo::Max,
                color: Color::Rgb("#00FF00".to_string()),
            },
        ],
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum S {
    Add,
    Del(usize),
    Edit(usize),
    Up(usize),
    Down(usize),
    Paste(usize),
    Cut(usize),
    InsRow(i32),
    DelRow(i32),
    InsCol(i32),
    DelCol(i32),
    Undo,
    Redo,
    Revert(usize),
    Reapply(usize),
}

type Listed = Vec<(String, String)>;

fn listed(m: &UserModel) -> Listed {
    m.get_conditional_formatting_list(0)
        .unwrap()
        .into_iter()
        .map(|v| (v.id, v.range))
        .collect()
}

fn ranks(m: &UserModel) -> Vec<u32> {
    m.get_conditional_formatting_list(0)
        .unwrap()
        .into_iter()
        .map(|v| v.priority)
        .collect()
}

fn book<'a>(priorities: &[u32]) -> UserModel<'a> {
    let mut m = new_empty_user_model();
    for (at, c) in ["A", "B", "C", "D"]
        .iter()
        .take(priorities.len())
        .enumerate()
    {
        m.model
            .add_conditional_formatting_named(0, &format!("{c}1:{c}5"), scale(), format!("s{at}"))
            .unwrap();
    }
    for (r, p) in m.model.workbook.worksheets[0]
        .conditional_formatting
        .iter_mut()
        .zip(priorities)
    {
        r.priority = *p;
    }
    m
}

fn storage(m: &UserModel, at: usize) -> u32 {
    m.get_conditional_formatting_list(0).unwrap()[at].index as u32
}

fn corner(cell: &str) -> (i32, i32) {
    let letters: String = cell
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    let column = letters
        .chars()
        .fold(0, |s, l| s * 26 + (l as i32 - 'A' as i32 + 1));
    (cell[letters.len()..].parse().unwrap(), column)
}

fn area(range: &str) -> (i32, i32, i32, i32) {
    let a = corner(range.split(':').next().unwrap());
    let b = corner(range.split(':').next_back().unwrap());
    (a.0, a.1, b.0, b.1)
}

struct World<'a> {
    m: UserModel<'a>,
    peer: UserModel<'a>,
    added: usize,
    sent: Vec<Vec<u8>>,
    kinds: Vec<S>,
    before: Vec<Listed>,
    after: Vec<Listed>,
    applied: Vec<bool>,
    applied_at: Vec<Vec<bool>>,
    undo_stack: Vec<(Listed, Listed, bool)>,
    redo_stack: Vec<(Listed, Listed, bool)>,
    redo_ready: Vec<usize>,
}

fn nothing_sent() -> Vec<u8> {
    let mut m = new_empty_user_model();
    m.flush_send_queue()
}

fn is_structural(s: &S) -> bool {
    matches!(s, S::InsRow(_) | S::DelRow(_) | S::InsCol(_) | S::DelCol(_))
}

impl<'a> World<'a> {
    fn new(p: &[u32]) -> Self {
        World {
            m: book(p),
            peer: book(p),
            added: 0,
            sent: vec![],
            kinds: vec![],
            before: vec![],
            after: vec![],
            applied: vec![],
            applied_at: vec![],
            undo_stack: vec![],
            redo_stack: vec![],
            redo_ready: vec![],
        }
    }

    fn menu(&self, external: bool, structural: bool) -> Vec<S> {
        let n = listed(&self.m).len();
        let mut v = vec![S::Add];
        for i in 0..n {
            v.extend([
                S::Del(i),
                S::Edit(i),
                S::Up(i),
                S::Down(i),
                S::Paste(i),
                S::Cut(i),
            ]);
        }
        if structural {
            v.extend([
                S::InsRow(2),
                S::DelRow(1),
                S::DelRow(3),
                S::InsCol(2),
                S::DelCol(1),
                S::DelCol(2),
            ]);
        }
        if external {
            for k in 0..self.kinds.len() {
                if self.sent[k] == nothing_sent() || is_structural(&self.kinds[k]) {
                    continue;
                }
                let latest_person = (0..self.kinds.len()).rev().find(|j| {
                    self.applied[*j]
                        && j % 2 == 0
                        && self.sent[*j] != nothing_sent()
                        && !is_structural(&self.kinds[*j])
                });
                if self.applied[k] && (k % 2 == 1 || Some(k) == latest_person) {
                    v.push(S::Revert(k));
                }
            }
            if let Some(k) = self.redo_ready.last() {
                if k % 2 == 0
                    && (*k + 1..self.kinds.len())
                        .all(|j| !self.applied[j] || self.sent[j] == nothing_sent())
                {
                    v.push(S::Reapply(*k));
                }
            }
        } else {
            if self.m.can_undo() {
                v.push(S::Undo);
            }
            if self.m.can_redo() {
                v.push(S::Redo);
            }
        }
        v
    }

    fn sync_peer(&mut self, bytes: &[u8], ctx: &str) {
        if bytes == nothing_sent() {
            return;
        }
        self.peer.apply_external_diffs(bytes).unwrap();
        assert_eq!(listed(&self.peer), listed(&self.m), "{ctx}: peer lists");
        let mut a = ranks(&self.peer);
        let mut b = ranks(&self.m);
        a.sort_unstable();
        b.sort_unstable();
        assert_eq!(a.len(), b.len(), "{ctx}: peer count");
    }

    fn check_ids(&self, ctx: &str, strict: bool) {
        let l = listed(&self.m);
        let mut ids: Vec<&String> = l.iter().map(|x| &x.0).collect();
        ids.sort();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n, "{ctx}: duplicate ids {l:?}");
        let pr = ranks(&self.m);
        if strict {
            for w in pr.windows(2) {
                assert!(
                    w[0] > w[1],
                    "{ctx}: priorities not strictly decreasing {pr:?}"
                );
            }
        }
    }

    fn check_one_to_n(&self, ctx: &str) {
        let pr = ranks(&self.m);
        let n = pr.len() as u32;
        let want: Vec<u32> = (1..=n).rev().collect();
        assert_eq!(pr, want, "{ctx}: priorities 1..n");
    }

    fn do_change(&mut self, s: S, ctx: &str) {
        let old = listed(&self.m);
        match s {
            S::Add => {
                self.added += 1;
                self.m
                    .add_conditional_formatting(0, &format!("Y{}", self.added), scale())
                    .unwrap();
            }
            S::Del(i) => {
                let ix = storage(&self.m, i);
                self.m.delete_conditional_formatting(0, ix).unwrap();
            }
            S::Edit(i) => {
                self.added += 1;
                let ix = storage(&self.m, i);
                self.m
                    .update_conditional_formatting(0, ix, &format!("Z{}", self.added), scale())
                    .unwrap();
            }
            S::Up(i) => {
                let ix = storage(&self.m, i);
                self.m.raise_conditional_formatting_priority(0, ix).unwrap();
            }
            S::Down(i) => {
                let ix = storage(&self.m, i);
                self.m.lower_conditional_formatting_priority(0, ix).unwrap();
            }
            S::Paste(i) => {
                self.added += 1;
                let (r, c, _, _) = area(&old[i].1);
                self.m.set_selected_cell(r, c).unwrap();
                self.m.set_selected_range(r, c, r, c).unwrap();
                let copied = self.m.copy_to_clipboard().unwrap();
                self.m
                    .set_selected_cell(500 + 20 * self.added as i32, 30)
                    .unwrap();
                self.m
                    .paste_from_clipboard(0, (r, c, r, c), &copied.data, false)
                    .unwrap();
            }
            S::Cut(i) => {
                self.added += 1;
                let a = area(&old[i].1);
                self.m.set_selected_cell(a.0, a.1).unwrap();
                self.m.set_selected_range(a.0, a.1, a.2, a.3).unwrap();
                let copied = self.m.copy_to_clipboard().unwrap();
                self.m
                    .set_selected_cell(2000 + 20 * self.added as i32, 40)
                    .unwrap();
                self.m
                    .paste_from_clipboard(0, a, &copied.data, true)
                    .unwrap();
            }
            S::InsRow(r) => self.m.insert_rows(0, r, 1).unwrap(),
            S::DelRow(r) => self
                .m
                .delete_rows(0, r, if r == 1 { 5 } else { 1 })
                .unwrap(),
            S::InsCol(c) => self.m.insert_columns(0, c, 1).unwrap(),
            S::DelCol(c) => self.m.delete_columns(0, c, 1).unwrap(),
            _ => unreachable!(),
        }
        let new = listed(&self.m);
        let ids = |l: &Listed| l.iter().map(|x| x.0.clone()).collect::<Vec<_>>();
        match s {
            S::Add => {
                assert_eq!(new.len(), old.len() + 1, "{ctx}: add count");
                assert_eq!(new[1..].to_vec(), old, "{ctx}: add keeps the rest in order");
                assert_eq!(new[0].1, format!("Y{}", self.added), "{ctx}: add on top");
            }
            S::Del(i) => {
                let mut want = old.clone();
                want.remove(i);
                assert_eq!(new, want, "{ctx}: delete");
            }
            S::Edit(i) => {
                let mut want = old.clone();
                want[i].1 = format!("Z{}", self.added);
                assert_eq!(new, want, "{ctx}: edit");
            }
            S::Up(i) => {
                let mut want = old.clone();
                if i > 0 {
                    want.swap(i, i - 1);
                }
                assert_eq!(new, want, "{ctx}: up");
            }
            S::Down(i) => {
                let mut want = old.clone();
                if i + 1 < want.len() {
                    want.swap(i, i + 1);
                }
                assert_eq!(new, want, "{ctx}: down");
            }
            S::Paste(_) => {
                assert!(new.len() > old.len(), "{ctx}: paste adds");
                let k = new.len() - old.len();
                assert_eq!(new[k..].to_vec(), old, "{ctx}: paste on top, rest in order");
            }
            S::Cut(_) => {
                assert_eq!(ids(&new), ids(&old), "{ctx}: cut keeps order");
            }
            _ => {
                let kept: Vec<String> = ids(&old)
                    .into_iter()
                    .filter(|id| new.iter().any(|x| &x.0 == id))
                    .collect();
                let got: Vec<String> = ids(&new)
                    .into_iter()
                    .filter(|id| old.iter().any(|x| &x.0 == id))
                    .collect();
                assert_eq!(got, kept, "{ctx}: structural keeps order of survivors");
                assert_eq!(new.len(), got.len(), "{ctx}: structural adds none");
            }
        }
        let untouched = matches!(s, S::Cut(_)) && new == old;
        if !is_structural(&s) && !untouched {
            self.check_one_to_n(ctx);
        }
        self.check_ids(ctx, !is_structural(&s));
    }

    fn step(&mut self, s: S, path: &str) {
        let ctx = format!("{path} -> {s:?}");
        match s {
            S::Undo => {
                let (b, a, st) = self.undo_stack.pop().unwrap();
                self.m.undo().unwrap();
                assert_eq!(listed(&self.m), b, "{ctx}: exact list after undo");
                self.check_ids(&ctx, !st);
                if !st {
                    self.check_one_to_n(&ctx);
                }
                self.redo_stack.push((b, a, st));
                let q = self.m.flush_send_queue();
                self.sync_peer(&q, &ctx);
            }
            S::Redo => {
                let (b, a, st) = self.redo_stack.pop().unwrap();
                self.m.redo().unwrap();
                assert_eq!(listed(&self.m), a, "{ctx}: exact list after redo");
                self.check_ids(&ctx, !st);
                if !st {
                    self.check_one_to_n(&ctx);
                }
                self.undo_stack.push((b, a, st));
                let q = self.m.flush_send_queue();
                self.sync_peer(&q, &ctx);
            }
            S::Revert(k) | S::Reapply(k) => {
                let revert = matches!(s, S::Revert(_));
                let bytes = if revert {
                    UserModel::invert_diffs(&self.sent[k]).unwrap()
                } else {
                    self.sent[k].clone()
                };
                self.m.apply_external_diffs(&bytes).unwrap();
                self.sync_peer(&bytes, &ctx);
                self.check_ids(&ctx, true);
                self.check_one_to_n(&ctx);
                let last = k + 1 == self.kinds.len();
                let mut state = self.applied.clone();
                state[k] = !revert;
                if revert && last && self.applied_at[k] == state {
                    assert_eq!(
                        listed(&self.m),
                        self.before[k],
                        "{ctx}: exact list after revert"
                    );
                }
                if !revert && last && self.applied_at[k] == self.applied {
                    assert_eq!(
                        listed(&self.m),
                        self.after[k],
                        "{ctx}: exact list after reapply"
                    );
                }
                self.applied[k] = !revert;
                if revert {
                    self.redo_ready.push(k);
                } else {
                    self.redo_ready.pop();
                }
            }
            _ => {
                let before = listed(&self.m);
                let applied_at = self.applied.clone();
                self.do_change(s, &ctx);
                let after = listed(&self.m);
                let q = self.m.flush_send_queue();
                self.sync_peer(&q, &ctx);
                let empty = q == nothing_sent();
                self.sent.push(q);
                self.kinds.push(s);
                self.before.push(before.clone());
                self.after.push(after.clone());
                self.redo_ready.clear();
                self.applied.push(true);
                self.applied_at.push(applied_at);
                if !empty {
                    self.undo_stack.push((before, after, is_structural(&s)));
                    self.redo_stack.clear();
                }
            }
        }
    }
}

fn explore(
    book_p: &[u32],
    taken: &mut Vec<S>,
    depth: usize,
    external: bool,
    structural: bool,
    runs: &mut u64,
) {
    let mut w = World::new(book_p);
    let mut path = format!("{book_p:?}");
    for s in taken.iter() {
        w.step(*s, &path);
        path = format!("{path} {s:?}");
    }
    if taken.len() == depth {
        return;
    }
    let menu = w.menu(external, structural);
    drop(w);
    for s in menu {
        taken.push(s);
        let mut w2 = World::new(book_p);
        let mut path = format!("{book_p:?}");
        for t in taken.iter() {
            w2.step(*t, &path);
            path = format!("{path} {t:?}");
        }
        *runs += 1;
        drop(w2);
        explore(book_p, taken, depth, external, structural, runs);
        taken.pop();
    }
}

const BOOKS: [&[u32]; 17] = [
    &[1],
    &[4],
    &[1, 2],
    &[2, 1],
    &[1, 1],
    &[3, 9],
    &[1, 2, 3],
    &[3, 2, 1],
    &[1, 1, 2],
    &[2, 2, 2],
    &[5, 10, 15],
    &[1, 3, 4],
    &[1, 2, 3, 4],
    &[4, 3, 2, 1],
    &[1, 1, 2, 2],
    &[5, 10, 15, 20],
    &[2, 9, 9, 4],
];

fn explore_all(depth: usize, external: bool, structural: bool, one_rule_only: bool) -> u64 {
    let mut runs = 0;
    for b in BOOKS {
        if one_rule_only && b.len() != 1 {
            continue;
        }
        explore(b, &mut Vec::new(), depth, external, structural, &mut runs);
    }
    runs
}

#[test]
fn every_two_step_run_with_row_and_column_moves_keeps_ids_ranks_and_the_exact_list_through_undo_and_redo(
) {
    assert!(explore_all(2, false, true, false) > 10_000);
}

#[test]
fn every_two_step_run_with_row_and_column_moves_keeps_ids_ranks_and_the_exact_list_when_sent_changes_are_taken_back(
) {
    assert!(explore_all(2, true, true, false) > 10_000);
}

#[test]
fn every_three_step_run_on_a_one_rule_book_keeps_ids_ranks_and_the_exact_list_through_undo_and_redo(
) {
    assert!(explore_all(3, false, false, true) > 1_000);
}

#[test]
fn every_three_step_run_on_a_one_rule_book_keeps_ids_ranks_and_the_exact_list_when_sent_changes_are_taken_back(
) {
    assert!(explore_all(3, true, false, true) > 1_000);
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn walks(external: bool) -> u64 {
    let mut count = 0;
    for b in BOOKS {
        for k in 0..200_u64 {
            let mut rng =
                Rng(0x9E3779B97F4A7C15u64 ^ (7919 + k + 1).wrapping_mul(0x2545F4914F6CDD1D));
            let mut w = World::new(b);
            let mut path = format!("{b:?}");
            for _ in 0..9 {
                let menu = w.menu(external, true);
                let s = menu[(rng.next() % menu.len() as u64) as usize];
                w.step(s, &path);
                path = format!("{path} {s:?}");
                count += 1;
            }
        }
    }
    count
}

#[test]
fn random_walks_with_row_and_column_moves_keep_ids_ranks_and_the_exact_list_through_undo_and_redo()
{
    assert_eq!(walks(false), 17 * 200 * 9);
}

#[test]
fn random_walks_with_row_and_column_moves_keep_ids_ranks_and_the_exact_list_when_sent_changes_are_taken_back(
) {
    assert_eq!(walks(true), 17 * 200 * 9);
}

fn stored_priorities(m: &UserModel) -> Vec<u32> {
    m.model.workbook.worksheets[0]
        .conditional_formatting
        .iter()
        .map(|rule| rule.priority)
        .collect()
}

#[test]
fn an_edit_sent_from_another_copy_ranks_a_gapped_book_one_to_n() {
    let mut sender = book(&[2, 5]);
    let at = storage(&sender, 0);
    sender
        .update_conditional_formatting(0, at, "Z1:Z2", scale())
        .unwrap();
    let sent = sender.flush_send_queue();

    let mut m = book(&[2, 5]);
    assert_eq!(stored_priorities(&m), vec![2, 5]);
    m.apply_external_diffs(&sent).unwrap();
    assert_eq!(stored_priorities(&m), vec![1, 2]);
    assert_eq!(listed(&m), listed(&sender));
}

#[test]
fn taking_back_an_edit_sent_from_another_copy_ranks_a_gapped_book_one_to_n() {
    let mut sender = book(&[2, 5]);
    let at = storage(&sender, 0);
    sender
        .update_conditional_formatting(0, at, "Z1:Z2", scale())
        .unwrap();
    let taken_back = UserModel::invert_diffs(&sender.flush_send_queue()).unwrap();

    let mut m = book(&[2, 5]);
    let before = listed(&m);
    m.apply_external_diffs(&taken_back).unwrap();
    assert_eq!(stored_priorities(&m), vec![1, 2]);
    assert_eq!(listed(&m), before);
}

#[test]
fn a_rule_that_loses_every_cell_to_a_deleted_column_leaves_the_rest_ranked_one_to_n() {
    let mut m = book(&[1, 2, 3]);
    m.delete_columns(0, 2, 1).unwrap();
    assert_eq!(listed(&m).len(), 2);
    let mut left = stored_priorities(&m);
    left.sort_unstable();
    assert_eq!(left, vec![1, 2]);
    m.undo().unwrap();
    assert_eq!(listed(&m).len(), 3);
    let mut back = stored_priorities(&m);
    back.sort_unstable();
    assert_eq!(back, vec![1, 2, 3]);
}

#[test]
fn undoing_an_add_recorded_without_an_id_takes_away_the_rule_at_that_rank_in_a_gapped_book() {
    let mut sender = book(&[1, 2]);
    sender
        .add_conditional_formatting(0, "F1:F5", scale())
        .unwrap();
    let mut queue: Vec<QueueDiffs> = decode_queue(&sender.flush_send_queue()).unwrap();
    let mut adds = 0;
    for entry in &mut queue {
        entry.r#type = DiffType::Undo;
        for diff in &mut entry.list {
            if let Diff::AddConditionalFormatting { priority, id, .. } = diff {
                *priority = 2;
                id.clear();
                adds += 1;
            }
        }
    }
    assert_eq!(adds, 1);

    let mut m = book(&[2, 5]);
    m.apply_external_diffs(&encode_queue(&queue)).unwrap();
    let left: Vec<String> = listed(&m).into_iter().map(|(id, _)| id).collect();
    assert_eq!(left, vec!["s0".to_string()]);
    assert_eq!(stored_priorities(&m), vec![1]);
}
