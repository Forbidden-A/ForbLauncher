//! Tests for finding the mod that causes a problem.

use std::{collections::HashSet, fs, path::Path};

use futures::executor::block_on;

use super::{
    BadMod, ProblemSearch,
    search::{Search, SearchedMod},
};
use crate::{Forb, ForbError, GameSettings, Instance, NamedMod, testing::forb};

fn named(name: &str) -> NamedMod {
    NamedMod {
        file: format!("{name}.jar"),
        name: name.into(),
    }
}

/// Mods by number, with what they need.
pub(super) fn search(needs: &[&[usize]]) -> Search {
    let mods = needs.iter().enumerate().map(|(place, needs)| SearchedMod {
        known_as: named(&place.to_string()),
        needs: needs.to_vec(),
    });
    Search::new(mods.collect())
}

/// Searches while the problem needs all of `bad`, returning them, and how many starts that
/// took.
fn run(mut search: Search, bad: &[usize]) -> (Vec<usize>, usize) {
    let mut starts = 0;
    while !search.done {
        let on = search.on();
        for place in &on {
            let needs = &search.mods[*place].needs;
            assert!(needs.iter().all(|it| on.contains(it)));
        }
        let ProblemSearch::Try { starts_left, .. } = search.state() else {
            panic!("it isn't done");
        };
        assert!(starts_left > 0);
        search.answer(bad.iter().all(|it| on.contains(it)));
        starts += 1;
        assert!(starts < 100);
    }
    let mut found = search.bad.clone();
    found.sort();
    (found, starts)
}

#[test]
fn finds_every_mod() {
    for count in 1..40 {
        let needs = vec![&[][..]; count];
        for bad in 0..count {
            let (found, starts) = run(search(&needs), &[bad]);
            assert_eq!(found, [bad]);
            assert!(starts <= ProblemSearch::starts_for(count));
        }
    }
    let many = vec![&[][..]; 200];
    assert!(run(search(&many), &[137]).1 <= 9);
}

#[test]
fn finds_mods_that_only_clash() {
    let needs = vec![&[][..]; 20];
    for (a, b) in [(0, 1), (3, 17), (18, 19), (0, 19)] {
        assert_eq!(run(search(&needs), &[a, b]).0, [a, b]);
    }
    assert_eq!(run(search(&needs), &[2, 9, 14]).0, [2, 9, 14]);
}

#[test]
fn keeps_what_mods_need() {
    // 3 and 5 need 0, 5 needs 4, and 1 and 2 need each other.
    let needs: [&[usize]; 6] = [&[], &[2], &[1], &[0], &[], &[0, 4]];
    for bad in [0, 1, 3, 4, 5] {
        assert_eq!(run(search(&needs), &[bad]).0, [bad]);
    }
    assert_eq!(search(&needs).needing(0), [3, 5]);
    assert_eq!(search(&needs).needing(1), [2]);
}

#[test]
fn notices_that_no_mod_causes_it() {
    let needs = vec![&[][..]; 10];
    let mut search = search(&needs);
    while !search.done {
        search.answer(true);
    }
    assert_eq!(search.state(), ProblemSearch::NoMod);
}

fn setup() -> (tempfile::TempDir, Forb, Instance) {
    let (root, forb) = forb();
    let settings = GameSettings::default();
    let new = forb.add_filled_instance("a", "1.21.1", None, &settings, |folder| {
        let to = &folder.minecraft();
        fs::create_dir_all(to.join("mods"))?;
        fs::create_dir_all(to.join("saves/World"))?;
        fs::write(to.join("options.txt"), "key_mod:1")?;
        fs::write(to.join("saves/World/level.dat"), "whole")?;
        for name in ["a.jar", "b.jar", "c.jar", "off.jar.disabled"] {
            fs::write(to.join("mods").join(name), "x")?;
        }
        Ok(())
    });
    let instance = block_on(new).unwrap();
    (root, forb, instance)
}

fn mods_on(minecraft: &Path) -> HashSet<String> {
    let names = fs::read_dir(minecraft.join("mods"))
        .unwrap()
        .flatten()
        .map(|it| it.file_name().into_string().unwrap());
    names.filter(|it| it.ends_with(".jar")).collect()
}

#[test]
fn puts_everything_back() {
    let (_root, forb, instance) = setup();
    let id = &instance.id;
    let minecraft = instance.minecraft_folder();
    let world = minecraft.join("saves/World/level.dat");
    let state = || {
        let instance = block_on(forb.find_instance(id)).unwrap();
        instance.problem_search
    };

    block_on(forb.start_problem_search(id)).unwrap();
    for error in [
        block_on(forb.start_problem_search(id)).unwrap_err(),
        block_on(forb.switch_file(id, "mods/a.jar", false)).unwrap_err(),
        block_on(forb.delete_world(id, "World")).unwrap_err(),
    ] {
        assert!(matches!(error, ForbError::SearchRunning));
    }
    let mut starts = 0;
    while let Some(ProblemSearch::Try { on, of, .. }) = state() {
        let now = mods_on(&minecraft);
        assert_eq!((now.len(), 3), (on, of));
        // What a game without its mods does to them.
        fs::write(&world, "holes").unwrap();
        fs::write(minecraft.join("options.txt"), "").unwrap();
        // Without a start, nobody can know.
        block_on(forb.answer_problem_search(id, true)).unwrap();
        assert_eq!(mods_on(&minecraft), now);
        instance.game_folder().note_try().unwrap();
        block_on(forb.answer_problem_search(id, now.contains("b.jar"))).unwrap();
        starts += 1;
    }
    assert!(starts <= 3);
    let bad = BadMod {
        known_as: named("b"),
        needed_by: Vec::new(),
    };
    assert_eq!(state(), Some(ProblemSearch::Found(vec![bad])));

    block_on(forb.end_problem_search(id, &["b.jar".into()])).unwrap();
    assert_eq!(state(), None);
    assert_eq!(
        mods_on(&minecraft),
        ["a.jar", "c.jar"].map(String::from).into()
    );
    assert_eq!(fs::read_to_string(&world).unwrap(), "whole");
    let options = fs::read_to_string(minecraft.join("options.txt")).unwrap();
    assert_eq!(options, "key_mod:1");
    assert!(!instance.path.join("problem-search").exists());
}

#[test]
#[cfg(unix)]
fn leaves_shared_worlds_alone() {
    let (root, forb, instance) = setup();
    let id = &instance.id;
    let minecraft = instance.minecraft_folder();
    let shared = root.path().join("shared");
    fs::rename(minecraft.join("saves"), &shared).unwrap();
    std::os::unix::fs::symlink(&shared, minecraft.join("saves")).unwrap();

    block_on(forb.start_problem_search(id)).unwrap();
    fs::write(minecraft.join("saves/World/level.dat"), "holes").unwrap();
    block_on(forb.end_problem_search(id, &[])).unwrap();
    assert_eq!(mods_on(&minecraft).len(), 3);
    assert!(minecraft.join("saves").is_symlink());
    let world = fs::read_to_string(shared.join("World/level.dat"));
    assert_eq!(world.unwrap(), "whole");
}
