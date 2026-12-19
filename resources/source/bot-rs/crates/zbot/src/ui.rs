//! Единая панель: кнопки, стек переходов «назад» по каждому пользователю.
use crate::menu::{Item, Rows};
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Btn {
    Cb(String, String),
    Url(String, String),
}

pub type Grid = Vec<Vec<Btn>>;

pub fn grid(rows: &Rows) -> Grid {
    rows.iter()
        .map(|r| {
            r.iter()
                .map(|i| match i {
                    Item::Cb(t, d) => Btn::Cb(t.to_string(), d.to_string()),
                    Item::Url(t, u) => Btn::Url(t.to_string(), u.to_string()),
                })
                .collect()
        })
        .collect()
}

pub fn cb(text: &str, data: &str) -> Btn {
    Btn::Cb(text.to_string(), data.to_string())
}

/// Строка «шаг назад / в главное меню» для глубоких экранов.
pub fn nav_row() -> Vec<Btn> {
    vec![cb("⬅️ Назад", "nav_back"), cb("🏠 В главное меню", "menu_main")]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    Main,
    Sys,
    Terminal,
    Access,
    Volume,
    Hardware,
    Status,
    Rgb,
    Screen,
    Timer,
    Perms,
    Workers,
    Custom,
    Sounds,
    Board,
    History,
    Siren,
    Clean,
    Media,
    Themes,
    FakeBan,
    /// Результаты и подтверждения: не запоминаются как место, куда можно вернуться.
    Leaf,
}

#[derive(Default)]
pub struct NavState {
    stacks: Mutex<HashMap<i64, Vec<Nav>>>,
}

impl NavState {
    /// Переход на экран. Возвращает глубину стека (1 = главное меню).
    pub fn go(&self, user: i64, to: Nav) -> usize {
        let mut m = self.stacks.lock().unwrap_or_else(|e| e.into_inner());
        let st = m.entry(user).or_insert_with(|| vec![Nav::Main]);
        if to == Nav::Main {
            *st = vec![Nav::Main];
        } else if let Some(pos) = st.iter().position(|n| *n == to && to != Nav::Leaf) {
            st.truncate(pos + 1); // уже были здесь: это возврат, а не новый шаг
        } else if st.last() != Some(&to) {
            st.push(to);
        }
        st.len()
    }

    /// Шаг назад. Всегда возвращает экран, на который перейти (при пустом стеке главное меню).
    pub fn back(&self, user: i64) -> Nav {
        let mut m = self.stacks.lock().unwrap_or_else(|e| e.into_inner());
        let st = m.entry(user).or_insert_with(|| vec![Nav::Main]);
        if st.len() > 1 {
            st.pop();
        }
        // листья при возврате не показываем
        while st.len() > 1 && st.last() == Some(&Nav::Leaf) {
            st.pop();
        }
        *st.last().unwrap_or(&Nav::Main)
    }

    pub fn reset(&self, user: i64) {
        self.stacks.lock().unwrap_or_else(|e| e.into_inner()).insert(user, vec![Nav::Main]);
    }

    #[cfg(test)]
    pub fn depth(&self, user: i64) -> usize {
        self.stacks.lock().unwrap_or_else(|e| e.into_inner()).get(&user).map_or(1, Vec::len)
    }
}

/// Нужна ли строка «Назад» под экраном: листья всегда, остальные глубже первого уровня.
pub fn needs_nav_row(nav: Nav, depth: usize) -> bool {
    nav != Nav::Main && (nav == Nav::Leaf || depth > 2)
}

/// Кнопка «назад» всегда крайняя слева в своём ряду: рядом с «Обновить» и другими кнопками она не уезжает вправо.
fn back_left(g: &mut Grid) {
    for row in g.iter_mut().filter(|r| r.len() > 1) {
        // «🔄 Обновить» главного меню тоже ведёт в `menu_main`, поэтому «назад» узнаётся по стрелке в подписи
        let back = |b: &Btn, key: &str| matches!(b, Btn::Cb(t, d) if d == key && t.starts_with('⬅'));
        let pos = row.iter().position(|b| back(b, "nav_back")).or_else(|| row.iter().position(|b| back(b, "menu_main")));
        if let Some(i) = pos.filter(|i| *i > 0) {
            let b = row.remove(i);
            row.insert(0, b);
        }
    }
}

/// У каждого экрана, кроме главного, есть путь назад: если своих кнопок «назад» или «в меню» нет, добавляется общий ряд.
pub fn ensure_way_back(g: &mut Grid, nav: Nav, depth: usize) {
    back_left(g);
    let has_way_back = g.iter().flatten().any(|b| matches!(b, Btn::Cb(_, d) if d == "menu_main" || d == "nav_back"));
    if needs_nav_row(nav, depth) || (nav != Nav::Main && !has_way_back) {
        g.push(nav_row());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_button_goes_left() {
        let cb = |t: &str, d: &str| Btn::Cb(t.into(), d.into());
        let mut g = vec![vec![cb("Обновить", "menu_volume"), cb("⬅️ Назад", "nav_back")], vec![cb("⬅️ Назад", "nav_back"), cb("⬅️ В меню", "menu_main")], vec![cb("A", "a"), cb("B", "b")], vec![cb("Канал", "url"), cb("🔄 Обновить", "menu_main")]];
        back_left(&mut g);
        assert!(matches!(&g[0][0], Btn::Cb(_, d) if d == "nav_back") && matches!(&g[0][1], Btn::Cb(_, d) if d == "menu_volume"));
        assert!(matches!(&g[1][0], Btn::Cb(_, d) if d == "nav_back"), "уже слева: не трогается");
        assert!(matches!(&g[2][0], Btn::Cb(_, d) if d == "a"));
        assert!(matches!(&g[3][1], Btn::Cb(_, d) if d == "menu_main"), "«Обновить» главного меню остаётся на месте");
    }

    #[test]
    fn back_walks_one_step_up_to_main() {
        let n = NavState::default();
        assert_eq!(n.go(1, Nav::Sys), 2);
        assert_eq!(n.go(1, Nav::Terminal), 3);
        assert_eq!(n.go(1, Nav::Leaf), 4);
        assert_eq!(n.back(1), Nav::Terminal);
        assert_eq!(n.back(1), Nav::Sys);
        assert_eq!(n.back(1), Nav::Main);
        assert_eq!(n.back(1), Nav::Main, "глубже главного не уходит");
    }

    #[test]
    fn refresh_and_revisit_do_not_grow_the_stack() {
        let n = NavState::default();
        n.go(1, Nav::Volume);
        assert_eq!(n.go(1, Nav::Volume), 2, "обновление");
        n.go(1, Nav::Sys);
        n.go(1, Nav::Terminal);
        assert_eq!(n.go(1, Nav::Sys), 3, "возврат в уже открытый экран обрезает стек");
        assert_eq!(n.go(1, Nav::Main), 1);
    }

    #[test]
    fn leaves_collapse_and_users_are_independent() {
        let n = NavState::default();
        n.go(1, Nav::Terminal);
        n.go(1, Nav::Leaf);
        n.go(1, Nav::Leaf);
        assert_eq!(n.depth(1), 3, "подряд идущие листья занимают одно место");
        assert_eq!(n.depth(2), 1);
        assert_eq!(n.back(1), Nav::Terminal);
    }

    #[test]
    fn nav_row_policy() {
        assert!(!needs_nav_row(Nav::Main, 1));
        assert!(!needs_nav_row(Nav::Sys, 2), "первый уровень: есть своя кнопка в главное меню");
        assert!(needs_nav_row(Nav::Terminal, 3));
        assert!(needs_nav_row(Nav::Leaf, 2));
        let r = nav_row();
        assert_eq!(r, vec![cb("⬅️ Назад", "nav_back"), cb("🏠 В главное меню", "menu_main")]);
    }

    #[test]
    fn every_screen_but_main_has_a_way_back() {
        let mut empty: Grid = vec![];
        ensure_way_back(&mut empty, Nav::Workers, 2);
        assert_eq!(empty.len(), 1, "экран без кнопок получает ряд возврата");
        let mut own: Grid = vec![vec![Btn::Cb("⬅️ В главное меню".into(), "menu_main".into())]];
        ensure_way_back(&mut own, Nav::Volume, 2);
        assert_eq!(own.len(), 1, "свой возврат не дублируется");
        let mut other: Grid = vec![vec![Btn::Cb("Действие".into(), "x".into())]];
        ensure_way_back(&mut other, Nav::History, 2);
        assert_eq!(other.len(), 2, "второй уровень без своих кнопок возврата получает общий ряд");
        let mut main: Grid = vec![vec![Btn::Cb("Действие".into(), "x".into())]];
        ensure_way_back(&mut main, Nav::Main, 1);
        assert_eq!(main.len(), 1, "на главном экране возврата нет");
    }
}
