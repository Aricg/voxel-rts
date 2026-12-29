//! The building rules and the villager loop, played without a window.

use bevy::math::{IVec2, IVec3, Vec3Swizzles, ivec2, ivec3, vec3};
use voxel_rts::sim::blueprint::{Site, SiteKind};
use voxel_rts::sim::farm::Growth;
use voxel_rts::sim::gate::Gate;
use voxel_rts::sim::plan::{Cell, Tool, stroke};
use voxel_rts::sim::season::Season;
use voxel_rts::sim::voxel::{Material, Voxel};
use voxel_rts::sim::{
    Activity, MOST_IN_LINE, MOST_IN_ONE_SPACE, ONE_SPACE, PLAYER, RIVAL, SIZE, STEP, Settlement,
};

/// A quiet town that only does what the test paints.
fn town() -> Settlement {
    let mut t = Settlement::new(7);
    t.teams[PLAYER].growing = false;
    t.fires.accidents = false;
    t
}

/// Sets how far past the front line soldiers of both towns attack.
fn aggression(t: &mut Settlement, voxels: u32) {
    for team in &mut t.teams {
        team.aggression = voxels;
    }
}

fn drag(t: &mut Settlement, tool: Tool, size: i32, from: IVec2, to: IVec2) {
    for c in stroke(t.teams[PLAYER].hearth + from, t.teams[PLAYER].hearth + to) {
        t.paint(PLAYER, tool, c, size);
    }
}

fn run(t: &mut Settlement, seconds: f32) {
    for _ in 0..(seconds / STEP) as u32 {
        t.tick();
    }
}

/// Brings a town up to a number of people, for tests in which its homes could not hold enough.
fn settle(t: &mut Settlement, team: usize, people: usize) {
    let c = t.teams[team].hearth + ivec2(3, 3);
    while t.population(team) < people {
        t.add_villager(team, c, 0);
    }
}

/// Runs until nothing is left to build, and fails if that takes too long.
fn finish(t: &mut Settlement) {
    run(t, 1.0);
    for _ in 0..1200 {
        if t.work_left() == 0 {
            return;
        }
        run(t, 1.0);
    }
    panic!(
        "still {} voxels to build, stock {:?}",
        t.work_left(),
        t.teams[PLAYER].stock
    );
}

fn homes(t: &Settlement) -> Vec<Site> {
    t.homes().map(|(_, s)| s.clone()).collect()
}

/// Every voxel in the blueprint exists in the world.
fn assert_matches_blueprint(t: &Settlement) {
    for (p, part) in &t.blueprint.parts {
        assert_eq!(t.world.get(*p), part.voxel, "at {p}");
    }
}

/// The two voxels above a home's floor at a cell.
fn is_open(t: &Settlement, home: &Site, c: IVec2) -> bool {
    (1..=2).all(|y| !t.world.get(ivec3(c.x, home.floor + y, c.y)).is_solid())
}

#[test]
fn villagers_build_a_painted_home_with_walls_a_roof_and_a_door() {
    let mut t = town();
    drag(&mut t, Tool::Home, 9, ivec2(-20, 0), ivec2(-20, 0));
    finish(&mut t);
    assert_matches_blueprint(&t);

    let home = &homes(&t)[0];
    assert_eq!(home.cells.len(), 81);
    assert_eq!(
        home.doors.len(),
        1,
        "a home nobody reaches still gets one door"
    );
    for c in &home.cells {
        let covered =
            (home.floor + 3..home.floor + 20).any(|y| t.world.get(ivec3(c.x, y, c.y)).is_solid());
        assert!(covered, "no roof over {c}");
    }
}

#[test]
fn touching_homes_merge_into_one_building() {
    let mut t = town();
    drag(&mut t, Tool::Home, 9, ivec2(-26, 0), ivec2(-26, 0));
    drag(&mut t, Tool::Home, 9, ivec2(-14, 0), ivec2(-14, 0));
    finish(&mut t);
    assert_eq!(homes(&t).len(), 2);
    let wall = t.teams[PLAYER].hearth + ivec2(-22, 1);
    assert!(
        !is_open(&t, &homes(&t)[0], wall),
        "the first home ends in a wall here"
    );

    drag(&mut t, Tool::Home, 9, ivec2(-26, 0), ivec2(-14, 0));
    finish(&mut t);
    let merged = homes(&t);
    assert_eq!(merged.len(), 1);
    assert!(is_open(&t, &merged[0], wall), "the shared wall came down");
    assert_matches_blueprint(&t);
}

#[test]
fn a_path_opens_a_doorway_where_it_meets_a_wall() {
    let mut t = town();
    drag(&mut t, Tool::Home, 9, ivec2(-20, 0), ivec2(-20, 0));
    // Stops two voxels short of the wall at z = +4.
    drag(&mut t, Tool::Path, 3, ivec2(-20, 20), ivec2(-20, 8));
    finish(&mut t);
    let home = &homes(&t)[0];
    let front = t.teams[PLAYER].hearth.y + 4;
    assert!(
        home.doors
            .iter()
            .any(|d| d.y == front && (d.x - t.teams[PLAYER].hearth.x + 20).abs() <= 1)
    );
    for d in &home.doors {
        assert!(is_open(&t, home, *d));
    }
    let step = ivec3(t.teams[PLAYER].hearth.x - 20, home.floor, front + 1);
    assert!(t.world.get(step).is_path(), "paved up to the door");
}

#[test]
fn a_path_dragged_across_a_home_cuts_it_in_two() {
    let mut t = town();
    drag(&mut t, Tool::Home, 15, ivec2(-24, 0), ivec2(-24, 0));
    finish(&mut t);
    drag(&mut t, Tool::Path, 3, ivec2(-24, 14), ivec2(-24, -14));
    finish(&mut t);
    assert_matches_blueprint(&t);
    let halves = homes(&t);
    assert_eq!(halves.len(), 2);
    assert!(halves.iter().all(|h| h.cells.len() == 6 * 15));
    for z in -14..=14 {
        let c = t.teams[PLAYER].hearth + ivec2(-24, z);
        assert!(t.world.get(ivec3(c.x, t.world.surface(c), c.y)).is_path());
    }
}

#[test]
fn whatever_is_painted_last_takes_over() {
    let tools = [
        (Tool::Path, Cell::Path),
        (Tool::Home, Cell::Home),
        (Tool::Yard, Cell::Yard),
        (Tool::Farm, Cell::Farm),
        (Tool::Wall, Cell::Wall),
    ];
    for (below, _) in tools {
        for (above, cell) in tools {
            let mut t = town();
            let c = t.teams[PLAYER].hearth + ivec2(-22, 0);
            t.paint(PLAYER, below, c, 9);
            t.paint(PLAYER, above, c, 9);
            let crossing = matches!(
                (below, above),
                (Tool::Path, Tool::Wall) | (Tool::Wall, Tool::Path)
            );
            let expected = if crossing { Cell::Gate } else { cell };
            assert_eq!(t.plan.get(c), expected, "{above:?} over {below:?}");
        }
    }
}

/// A town where nobody can gather, so its stores only change through building.
fn sealed_town() -> Settlement {
    let mut t = town();
    for d in &mut t.world.deposits {
        d.claimed = 1000;
    }
    t.teams[PLAYER].stock.wood = 400;
    t.teams[PLAYER].stock.stone = 400;
    t
}

#[test]
fn taking_a_building_down_returns_what_it_cost() {
    // Far enough from the yard to leave its fence alone.
    let spot = ivec2(-24, 0);
    for (tool, size) in [(Tool::Home, 9), (Tool::Wall, 5)] {
        let mut t = sealed_town();
        let before = t.teams[PLAYER].stock;
        drag(&mut t, tool, size, spot, spot);
        finish(&mut t);
        run(&mut t, 20.0);
        let built = t.teams[PLAYER].stock;
        assert!(built.stone < before.stone, "{tool:?}");
        // Paving is free, so this gives everything back.
        let over = if tool == Tool::Home {
            Tool::Path
        } else {
            Tool::Erase
        };
        drag(&mut t, over, size, spot, spot);
        finish(&mut t);
        run(&mut t, 20.0);
        assert_eq!(t.teams[PLAYER].stock, before, "{tool:?}");
    }
}

#[test]
fn burnt_material_does_not_come_back() {
    let mut t = sealed_town();
    let before = t.teams[PLAYER].stock;
    drag(&mut t, Tool::Home, 9, ivec2(-24, 0), ivec2(-24, 0));
    finish(&mut t);
    let crew = std::mem::take(&mut t.villagers);
    drag(&mut t, Tool::Fire, 3, ivec2(-24, 0), ivec2(-24, 0));
    burn_out(&mut t);
    drag(&mut t, Tool::Erase, 13, ivec2(-24, 0), ivec2(-24, 0));
    t.villagers.extend(crew);
    finish(&mut t);
    run(&mut t, 20.0);
    assert!(t.teams[PLAYER].stock.wood < before.wood);
}

#[test]
fn a_path_over_water_becomes_a_bridge() {
    let mut t = town();
    let c = voxel_rts::sim::all_cells()
        .find(|c| (*c - ivec2(368, 316)).abs().max_element() < 6 && t.world.is_water(*c))
        .expect("the lake");
    t.paint(PLAYER, Tool::Home, c, 9);
    assert_eq!(t.plan.get(c), Cell::Empty, "no homes on water");
    t.paint(PLAYER, Tool::Path, c, 1);
    run(&mut t, 0.2);
    let deck = ivec3(c.x, t.world.surface(c), c.y);
    assert_eq!(t.blueprint.parts[&deck].voxel, Voxel::Bridge);
}

#[test]
fn erasing_a_home_restores_the_meadow() {
    let mut t = town();
    drag(&mut t, Tool::Home, 9, ivec2(-20, 0), ivec2(-20, 0));
    finish(&mut t);
    drag(&mut t, Tool::Erase, 13, ivec2(-20, 0), ivec2(-20, 0));
    finish(&mut t);
    for dx in -7..=7 {
        for dz in -7..=7 {
            for y in 5..40 {
                let p = ivec3(
                    t.teams[PLAYER].hearth.x - 20 + dx,
                    y,
                    t.teams[PLAYER].hearth.y + dz,
                );
                assert_eq!(t.world.get(p), t.world.natural(p), "at {p}");
            }
        }
    }
}

#[test]
fn trees_and_boulders_are_cleared_before_building() {
    let mut t = town();
    let tree = t.world.deposits.iter().position(|d| {
        d.voxels[0].1 != Voxel::Boulder
            && (d.cell - t.teams[PLAYER].hearth).abs().max_element() < 45
    });
    let id = tree.expect("a tree near the start");
    let c = t.world.deposits[id].cell;
    t.paint(PLAYER, Tool::Home, c, 7);
    finish(&mut t);
    assert_eq!(t.world.deposits[id].loads, 0);
    assert_eq!(homes(&t).len(), 1);
    assert_matches_blueprint(&t);
}

#[test]
fn only_a_few_people_work_on_the_same_boulder() {
    let mut t = town();
    settle(&mut t, PLAYER, 30);
    let h = t.teams[PLAYER].hearth;
    let boulders = (0..t.world.deposits.len())
        .filter(|id| t.world.deposits[*id].voxels[0].1 == Voxel::Boulder);
    let id = boulders
        .min_by_key(|id| (t.world.deposits[*id].cell - h).length_squared())
        .expect("a boulder");
    t.paint(PLAYER, Tool::Home, t.world.deposits[id].cell, 9);
    let mut most = 0;
    for _ in 0..(300.0 / STEP) as u32 {
        t.tick();
        let gather = Activity::Gather { deposit: id };
        most = most.max(t.villagers.iter().filter(|v| v.activity == gather).count());
        if t.world.deposits[id].loads == 0 {
            break;
        }
    }
    assert_eq!(t.world.deposits[id].loads, 0, "the boulder is still there");
    assert_eq!(most, MOST_IN_ONE_SPACE);
    finish(&mut t);
    assert_matches_blueprint(&t);
}

#[test]
fn the_town_grows_by_itself_but_not_where_the_player_erased() {
    let mut t = Settlement::new(7);
    t.teams[PLAYER].growing = true;
    drag(&mut t, Tool::Path, 3, ivec2(-40, 11), ivec2(30, 11));
    drag(&mut t, Tool::Home, 9, ivec2(-20, 20), ivec2(-20, 20));
    // A strip along the street that should stay empty.
    drag(&mut t, Tool::Erase, 7, ivec2(-40, 3), ivec2(-14, 3));
    run(&mut t, 900.0);

    let area: usize = homes(&t).iter().map(|s| s.cells.len()).sum();
    assert!(homes(&t).len() >= 3, "only {} homes", homes(&t).len());
    assert!(area > 300, "only {area} cells of home");
    assert!(
        t.villagers.len() > 12,
        "only {} villagers",
        t.villagers.len()
    );
    assert!(homes(&t).iter().all(|s| s.kind == SiteKind::Home));
    for x in -40..=-14 {
        assert_eq!(
            t.plan.get(t.teams[PLAYER].hearth + ivec2(x, 3)),
            Cell::Empty
        );
    }
}

#[test]
fn the_same_seed_and_strokes_give_the_same_town() {
    let play = || {
        let mut t = Settlement::new(11);
        drag(&mut t, Tool::Path, 3, ivec2(-30, 11), ivec2(30, 11));
        drag(&mut t, Tool::Home, 9, ivec2(-20, 20), ivec2(-12, 20));
        run(&mut t, 200.0);
        let feet: Vec<_> = t.villagers.iter().map(|v| v.pos).collect();
        (t.teams[PLAYER].stock, feet, t.blueprint.parts.len())
    };
    assert_eq!(play(), play());
}

/// Paints a square ring of wall around the hearth.
fn ring(t: &mut Settlement, r: i32) {
    let corners = [ivec2(-r, -r), ivec2(r, -r), ivec2(r, r), ivec2(-r, r)];
    for i in 0..4 {
        drag(t, Tool::Wall, 3, corners[i], corners[(i + 1) % 4]);
    }
}

fn gates(t: &Settlement) -> Vec<IVec2> {
    let walls = t
        .blueprint
        .sites
        .iter()
        .filter(|s| s.kind == SiteKind::Wall);
    walls.flat_map(|s| s.doors.iter().copied()).collect()
}

#[test]
fn a_wall_and_a_path_that_cross_make_a_gate_whichever_comes_first() {
    for wall_first in [true, false] {
        let mut t = town();
        t.teams[PLAYER].stock.stone = 400;
        for wall in [wall_first, !wall_first] {
            if wall {
                drag(&mut t, Tool::Wall, 3, ivec2(-20, -16), ivec2(-20, 16));
            } else {
                drag(&mut t, Tool::Path, 3, ivec2(-30, 0), ivec2(-10, 0));
            }
        }
        finish(&mut t);
        assert_matches_blueprint(&t);
        assert_eq!(gates(&t).len(), 9);
        for z in -16..=16 {
            let c = t.teams[PLAYER].hearth + ivec2(-20, z);
            let low = t.world.walk(c).floor as i32 == t.world.surface(c);
            assert_eq!(low, z.abs() <= 1, "at {z}");
        }
    }
}

#[test]
fn a_ring_wall_that_no_path_crosses_gets_one_gate() {
    let mut t = town();
    ring(&mut t, 15);
    run(&mut t, 0.2);
    assert_eq!(gates(&t).len(), 9);
    drag(&mut t, Tool::Path, 3, ivec2(0, 9), ivec2(0, 22));
    run(&mut t, 0.2);
    let g = gates(&t);
    assert_eq!(g.len(), 9, "the path's gate is enough");
    assert!(
        g.iter()
            .all(|c| (c.x - t.teams[PLAYER].hearth.x).abs() <= 1)
    );
}

#[test]
fn erasing_a_wall_restores_the_meadow() {
    let mut t = town();
    t.teams[PLAYER].stock.stone = 200;
    drag(&mut t, Tool::Wall, 3, ivec2(-20, -8), ivec2(-20, 8));
    finish(&mut t);
    drag(&mut t, Tool::Erase, 9, ivec2(-20, -10), ivec2(-20, 10));
    finish(&mut t);
    for c in voxel_rts::sim::plan::stamp(t.teams[PLAYER].hearth + ivec2(-20, 0), 27) {
        if (c.x - t.teams[PLAYER].hearth.x + 20).abs() <= 4 {
            for y in 5..40 {
                let p = ivec3(c.x, y, c.y);
                assert_eq!(t.world.get(p), t.world.natural(p), "at {p}");
            }
        }
    }
}

fn fences(t: &Settlement) -> usize {
    let parts = t.blueprint.parts.values();
    parts.filter(|p| p.voxel == Voxel::Fence).count()
}

#[test]
fn villagers_till_and_sow_a_field_and_it_ripens() {
    let mut t = town();
    drag(&mut t, Tool::Farm, 15, ivec2(-22, 0), ivec2(-22, 0));
    finish(&mut t);
    assert_matches_blueprint(&t);
    assert!(fences(&t) > 0);
    run(&mut t, 60.0);
    assert!(t.fields.crops().count() > 80);
    assert!(t.fields.crops().all(|c| c.growth != Growth::Bare));
    run_to(&mut t, Season::Autumn);
    for crop in t.fields.crops() {
        assert_eq!(crop.growth, Growth::Ripe);
        let c = crop.bed.cell;
        assert!(t.world.get(ivec3(c.x, crop.bed.soil + 1, c.y)).is_crop());
    }
}

#[test]
fn a_path_cuts_a_lane_through_a_field_and_opens_its_fence() {
    let mut t = town();
    drag(&mut t, Tool::Farm, 15, ivec2(-22, 0), ivec2(-22, 0));
    finish(&mut t);
    let before = fences(&t);
    drag(&mut t, Tool::Path, 1, ivec2(-22, 12), ivec2(-22, -12));
    finish(&mut t);
    let fields = t
        .blueprint
        .sites
        .iter()
        .filter(|s| s.kind == SiteKind::Farm);
    assert_eq!(fields.count(), 2);
    assert!(fences(&t) < before);
    for z in -7..=7 {
        let c = t.teams[PLAYER].hearth + ivec2(-22, z);
        assert!(t.world.get(ivec3(c.x, t.world.surface(c), c.y)).is_path());
    }
}

#[test]
fn a_home_replaces_a_field_and_a_field_replaces_a_home() {
    let mut t = town();
    drag(&mut t, Tool::Farm, 15, ivec2(-22, 0), ivec2(-22, 0));
    run(&mut t, 90.0);
    drag(&mut t, Tool::Home, 7, ivec2(-22, 0), ivec2(-22, 0));
    finish(&mut t);
    let home = &homes(&t)[0];
    assert_eq!(home.cells.len(), 49);
    for c in &home.cells {
        assert!(!t.world.get(ivec3(c.x, home.floor + 1, c.y)).is_crop());
    }
    drag(&mut t, Tool::Farm, 15, ivec2(-22, 0), ivec2(-22, 0));
    finish(&mut t);
    assert!(homes(&t).is_empty());
    assert_matches_blueprint(&t);
}

#[test]
fn erasing_a_field_restores_the_meadow() {
    let mut t = town();
    drag(&mut t, Tool::Farm, 11, ivec2(-22, 0), ivec2(-22, 0));
    run(&mut t, 120.0);
    drag(&mut t, Tool::Erase, 15, ivec2(-22, 0), ivec2(-22, 0));
    finish(&mut t);
    for c in voxel_rts::sim::plan::stamp(t.teams[PLAYER].hearth + ivec2(-22, 0), 15) {
        for y in 5..40 {
            let p = ivec3(c.x, y, c.y);
            assert_eq!(t.world.get(p), t.world.natural(p), "at {p}");
        }
    }
}

/// Runs until a season begins.
fn run_to(t: &mut Settlement, season: Season) {
    for _ in 0..500 {
        if t.calendar().season == season {
            return;
        }
        run(t, 1.0);
    }
    panic!("{season:?} never came");
}

#[test]
fn a_field_painted_in_autumn_waits_for_spring() {
    let mut t = town();
    run_to(&mut t, Season::Autumn);
    drag(&mut t, Tool::Farm, 11, ivec2(-22, 0), ivec2(-22, 0));
    finish(&mut t);
    run_to(&mut t, Season::Winter);
    run(&mut t, 60.0);
    assert_eq!(t.calendar().snow(), 1.0);
    assert!(t.fields.crops().all(|c| c.growth == Growth::Bare));
    run_to(&mut t, Season::Spring);
    assert_eq!(t.calendar().year, 2);
    run(&mut t, 80.0);
    assert!(t.fields.crops().all(|c| c.growth != Growth::Bare));
}

#[test]
fn a_field_painted_by_midsummer_ripens_before_the_frost() {
    let mut t = town();
    run_to(&mut t, Season::Summer);
    run(&mut t, 15.0);
    drag(&mut t, Tool::Farm, 11, ivec2(-22, 0), ivec2(-22, 0));
    run_to(&mut t, Season::Autumn);
    run(&mut t, 110.0);
    let ripened =
        |c: &voxel_rts::sim::farm::Crop| matches!(c.growth, Growth::Ripe | Growth::Stubble);
    assert!(t.fields.crops().all(ripened));
}

#[test]
fn villagers_bring_the_harvest_in_and_sow_again_next_year() {
    let mut t = town();
    drag(&mut t, Tool::Farm, 15, ivec2(-22, 0), ivec2(-22, 0));
    run_to(&mut t, Season::Autumn);
    assert!(t.fields.crops().all(|c| c.growth == Growth::Ripe));
    let (beds, before) = (t.fields.crops().count() as u32, t.teams[PLAYER].stock.food);
    run_to(&mut t, Season::Winter);
    assert!(t.fields.crops().all(|c| c.growth == Growth::Stubble));
    assert!(t.teams[PLAYER].harvested >= beds / 2);
    assert_eq!(
        t.teams[PLAYER].stock.food,
        before + t.teams[PLAYER].harvested
    );
    run_to(&mut t, Season::Summer);
    let sown =
        |c: &voxel_rts::sim::farm::Crop| matches!(c.growth, Growth::Growing(_) | Growth::Ripe);
    assert!(t.fields.crops().all(sown));
}

#[test]
fn a_large_town_eats_from_its_stores_and_nobody_joins_a_hungry_one() {
    let mut t = town();
    drag(&mut t, Tool::Home, 15, ivec2(-24, 0), ivec2(-24, 0));
    drag(&mut t, Tool::Home, 15, ivec2(24, 0), ivec2(24, 0));
    run(&mut t, 600.0);
    let people = t.villagers.len();
    assert!(t.mouths(PLAYER) > 0, "only {people} villagers");
    assert!(t.teams[PLAYER].stock.food < 40);
    t.teams[PLAYER].stock.food = 0;
    assert!(t.is_hungry(PLAYER));
    run(&mut t, 60.0);
    assert_eq!(t.villagers.len(), people);
}

#[test]
fn as_many_newcomers_join_as_the_food_and_homes_allow() {
    let mut t = town();
    drag(&mut t, Tool::Home, 15, ivec2(-24, 0), ivec2(-24, 0));
    drag(&mut t, Tool::Home, 15, ivec2(24, 0), ivec2(24, 0));
    finish(&mut t);
    let beds = t.beds(PLAYER);
    assert!(beds > 14, "only {beds} beds");
    t.teams[PLAYER].stock.food = 400;
    assert_eq!(t.population(PLAYER) + t.newcomers_expected(PLAYER), beds);
    t.villagers.truncate(6);
    t.teams[PLAYER].stock.food = 2;
    assert_eq!(t.newcomers_expected(PLAYER), 8);
    run(&mut t, 90.0);
    assert_eq!(t.population(PLAYER), 14);
    assert_eq!(t.newcomers_expected(PLAYER), 0);
}

#[test]
fn people_with_nothing_to_do_count_as_idle_until_there_is_work() {
    let mut t = town();
    // Full yards, so nobody goes out to gather.
    t.teams[PLAYER].stock.wood = 400;
    t.teams[PLAYER].stock.stone = 400;
    run(&mut t, 5.0);
    // Nobody seems busy for a moment between two strolls.
    for _ in 0..300 {
        t.tick();
        assert_eq!(t.idle(PLAYER), t.workers(PLAYER));
    }
    drag(&mut t, Tool::Home, 9, ivec2(-14, 0), ivec2(-14, 0));
    run(&mut t, 10.0);
    assert!(t.idle(PLAYER) < t.workers(PLAYER));
}

#[test]
fn the_wood_and_stone_a_town_needs_are_what_its_builders_use() {
    let mut t = town();
    // Nobody can gather, so the stores only go down.
    for d in &mut t.world.deposits {
        d.claimed = 1000;
    }
    // Away from the yard, whose fence would open and give some wood back.
    drag(&mut t, Tool::Home, 9, ivec2(-20, 0), ivec2(-20, 0));
    drag(&mut t, Tool::Wall, 3, ivec2(14, -5), ivec2(14, 5));
    t.teams[PLAYER].stock.wood = 0;
    t.teams[PLAYER].stock.stone = 0;
    run(&mut t, 0.2);
    let need = t.needed(PLAYER);
    assert!(need.wood > 0 && need.stone > 8, "{need:?}");
    t.teams[PLAYER].stock.wood = need.wood;
    t.teams[PLAYER].stock.stone = need.stone;
    finish(&mut t);
    let left = t.teams[PLAYER].stock;
    // Wall builders use both, and always leave eight units of each for homes. Builders who look
    // ahead for room may join up loads, which saves a few, but they never need more.
    assert!((8..=16).contains(&left.wood), "{left:?}");
    assert!((8..=16).contains(&left.stone), "{left:?}");
    assert_eq!(t.needed(PLAYER).stone, 0);
}

/// Runs until every fire is out.
fn burn_out(t: &mut Settlement) {
    for _ in 0..300 {
        run(t, 1.0);
        if t.fires.is_empty() {
            return;
        }
    }
    panic!("{} flames still burning", t.fires.len());
}

#[test]
fn villagers_save_much_of_a_burning_home_and_rebuild_the_rest() {
    let play = |help: bool| {
        let mut t = town();
        drag(&mut t, Tool::Home, 11, ivec2(-20, 0), ivec2(-20, 0));
        finish(&mut t);
        let crew = if help {
            Vec::new()
        } else {
            std::mem::take(&mut t.villagers)
        };
        drag(&mut t, Tool::Fire, 3, ivec2(-20, 0), ivec2(-20, 0));
        burn_out(&mut t);
        let burnt = t.fires.burnt;
        assert!(burnt > 0);
        t.villagers.extend(crew);
        run(&mut t, 1.0);
        assert!(t.work_left() > 0, "nobody planned any repairs");
        finish(&mut t);
        assert_matches_blueprint(&t);
        burnt
    };
    let (helped, alone) = (play(true), play(false));
    assert!(alone > 200, "only {alone} voxels burnt with nobody there");
    assert!(
        helped * 3 < alone * 2,
        "{helped} burnt with help, {alone} without"
    );
}

/// The most people of a list who are within a space around one of them.
fn most_together(people: &[IVec2]) -> usize {
    let near = |a: &IVec2| {
        let close = |b: &&IVec2| (**b - *a).abs().max_element() <= ONE_SPACE;
        people.iter().filter(close).count()
    };
    people.iter().map(near).max().unwrap_or(0)
}

#[test]
fn red_paint_leaves_room_between_soldiers_but_a_line_stays_whole() {
    let mut t = garrison();
    settle(&mut t, PLAYER, 40);
    t.teams[PLAYER].soldier_share = 100;
    let at = t.teams[PLAYER].hearth + ivec2(-24, -30);
    t.paint(PLAYER, Tool::Rally, at, 9);
    let red: Vec<IVec2> = t.teams[PLAYER].rally.iter().map(|s| s.at).collect();
    assert!(red.len() >= MOST_IN_ONE_SPACE, "{red:?}");
    for c in &red {
        let near = red
            .iter()
            .filter(|q| (**q - *c).abs().max_element() <= ONE_SPACE);
        assert!(near.count() <= MOST_IN_LINE, "{red:?}");
    }
    t.erase_rally(PLAYER, at, 11);
    let line: Vec<IVec2> = (-6..=6).map(|y| at + ivec2(0, y)).collect();
    for c in &line {
        t.paint(PLAYER, Tool::Rally, *c, 1);
    }
    let can = line.iter().filter(|c| t.can_rally(PLAYER, **c)).count();
    assert_eq!(t.teams[PLAYER].rally.len(), can);
}

#[test]
fn soldiers_without_a_post_do_not_pile_up() {
    let mut t = garrison();
    settle(&mut t, PLAYER, 40);
    t.teams[PLAYER].soldier_share = 100;
    run(&mut t, 40.0);
    let mut most = 0;
    for _ in 0..30 {
        run(&mut t, 1.0);
        let still = t
            .people(PLAYER)
            .filter(|v| v.soldier && v.pos == v.previous);
        let still: Vec<IVec2> = still.map(|v| v.cell()).collect();
        most = most.max(most_together(&still));
    }
    // Each finds room for three, but others may join on either side of them.
    assert!(most <= MOST_IN_LINE, "{most} together");
}

#[test]
fn a_town_wall_stops_a_fire_that_would_jump_the_gap() {
    let lost_beyond = |wall: bool| {
        let mut t = town();
        t.teams[PLAYER].stock.stone = 400;
        if wall {
            drag(&mut t, Tool::Wall, 3, ivec2(-20, -15), ivec2(-20, 15));
            finish(&mut t);
        }
        t.villagers.clear();
        // Loose straw on both sides, with three bare voxels in between.
        let straw = |t: &mut Settlement, from: i32, to: i32| {
            for i in 0..(to - from) * 21 {
                let c = t.teams[PLAYER].hearth + ivec2(from + i / 21, i % 21 - 10);
                let p = ivec3(c.x, t.world.ground(c) + 1, c.y);
                t.world.set(p, Voxel::Straw);
            }
        };
        straw(&mut t, -24, -21);
        straw(&mut t, -18, -12);
        while t.wind().x < 0.9 {
            run(&mut t, 1.0);
        }
        drag(&mut t, Tool::Fire, 3, ivec2(-23, -10), ivec2(-23, 10));
        burn_out(&mut t);
        let beyond = voxel_rts::sim::all_cells().filter(|c| c.x > t.teams[PLAYER].hearth.x - 19);
        let kept = beyond.filter(|c| {
            let p = ivec3(c.x, t.world.ground(*c) + 1, c.y);
            t.world.get(p) == Voxel::Straw
        });
        6 * 21 - kept.count()
    };
    assert!(lost_beyond(false) > 20);
    assert_eq!(lost_beyond(true), 0);
}

#[test]
fn a_burnt_tree_leaves_a_stump_and_grows_back() {
    let mut t = town();
    let far = |c: IVec2| (c - t.teams[PLAYER].hearth).abs().max_element() > 70;
    let wooden = |d: &voxel_rts::sim::world::Deposit| d.voxels[0].1 != Voxel::Boulder;
    let deposits = t.world.deposits.iter();
    let id = deposits
        .enumerate()
        .position(|(_, d)| wooden(d) && far(d.cell))
        .expect("a tree in the woods");
    let c = t.world.deposits[id].cell;
    t.villagers.clear();
    t.paint(PLAYER, Tool::Fire, c, 5);
    burn_out(&mut t);
    let foot = ivec3(c.x, t.world.ground(c) + 1, c.y);
    assert_eq!(t.world.deposits[id].loads, 0);
    assert_eq!(t.world.get(foot), Voxel::Char);
    run(&mut t, 420.0);
    assert_eq!(t.world.get(foot), Voxel::Trunk);
}

/// Two towns, where the player's does nothing unless the test paints.
fn rivals() -> Settlement {
    let mut t = Settlement::with_rival(7);
    t.teams[PLAYER].growing = false;
    t.fires.accidents = false;
    t.attacks = 0;
    t
}

#[test]
fn the_rival_builds_a_town_of_its_own_and_leaves_the_players_standing() {
    let mut t = rivals();
    let before: Vec<IVec2> = t.plan.cells_of(Cell::Yard).collect();
    run(&mut t, 900.0);
    let kinds = |kind: SiteKind| {
        let sites = t.blueprint.sites.iter();
        sites.filter(|s| s.team == RIVAL && s.kind == kind).count()
    };
    assert!(kinds(SiteKind::Home) >= 4, "{}", kinds(SiteKind::Home));
    assert!(kinds(SiteKind::Path) >= 1);
    assert!(kinds(SiteKind::Farm) >= 1);
    assert!(t.population(RIVAL) > 12, "only {}", t.population(RIVAL));
    // By now the rival has soldiers, and all the land.
    assert!((1..=6).contains(&t.population(PLAYER)));
    assert_eq!(t.homes_of(PLAYER).count(), 0);
    for c in before {
        assert_eq!(t.plan.get(c), Cell::Yard);
    }
}

#[test]
fn neither_team_can_paint_on_or_against_the_others_ground() {
    let mut t = rivals();
    t.teams[RIVAL].growing = false;
    let c = t.teams[RIVAL].hearth;
    // The first yard reaches seven cells from the hearth, and four more stay open.
    for tool in [Tool::Home, Tool::Path, Tool::Wall, Tool::Erase] {
        assert!(!t.paint(PLAYER, tool, c, 21), "{tool:?}");
    }
    t.paint(PLAYER, Tool::Fire, c, 15);
    assert!(t.fires.is_empty());
}

#[test]
fn a_growing_town_builds_a_home_on_the_rivals_side() {
    let mut t = rivals();
    t.teams[PLAYER].growing = true;
    t.paint(PLAYER, Tool::Home, t.teams[PLAYER].hearth + ivec2(0, 20), 9);
    let there = t.teams[RIVAL].hearth - ivec2(34, 0);
    assert_eq!(t.plan.front.side(there), Some(RIVAL));
    assert!(!t.plan.takes_brush(PLAYER, Tool::Fire, there));
    assert!(t.paint(PLAYER, Tool::Home, there, 9));
    assert_eq!(t.plan.owner(there), Some(PLAYER));
    let is_built = |t: &Settlement| {
        t.homes_of(PLAYER).any(|(_, s)| {
            let mut parts = t.blueprint.parts.iter();
            s.cells.contains(&there)
                && parts.all(|(at, p)| {
                    !s.cells.contains(&ivec2(at.x, at.z)) || t.world.get(*at) == p.voxel
                })
        })
    };
    let mut seconds = 0;
    while !is_built(&t) && seconds < 600 {
        run(&mut t, 1.0);
        seconds += 1;
    }
    assert!(is_built(&t));
}

/// How far east the player's side reaches, level with the hearths.
fn front_line(t: &Settlement) -> i32 {
    let row = t.teams[PLAYER].hearth.y;
    let ours = |x: &i32| t.plan.front.side(ivec2(*x, row)) == Some(PLAYER);
    (t.teams[PLAYER].hearth.x..SIZE.x).take_while(ours).count() as i32 + t.teams[PLAYER].hearth.x
}

#[test]
fn buildings_push_the_front_line_and_plans_and_people_do_not() {
    let mut t = rivals();
    t.teams[RIVAL].growing = false;
    // Nobody is left to build for the rival, so only the player's town changes.
    t.villagers.retain(|v| v.team == PLAYER);
    run(&mut t, 2.0);
    let start = front_line(&t);
    assert!((start - SIZE.x / 2).abs() < 12, "starts at {start}");

    let home = t.teams[PLAYER].hearth + ivec2(20, 0);
    t.paint(PLAYER, Tool::Home, home, 11);
    let people = t.villagers.clone();
    t.villagers.clear();
    run(&mut t, 2.0);
    assert_eq!(front_line(&t), start, "a plan is not a building");

    t.villagers = people;
    for _ in 0..600 {
        t.villagers.retain(|v| v.team == PLAYER);
        run(&mut t, 1.0);
        if t.work_left_for(PLAYER) == 0 {
            break;
        }
    }
    run(&mut t, 2.0);
    let built = front_line(&t);
    assert!(built > start, "moved from {start} to {built}");

    t.paint(PLAYER, Tool::Erase, home, 13);
    for _ in 0..600 {
        t.villagers.retain(|v| v.team == PLAYER);
        run(&mut t, 1.0);
        if t.work_left_for(PLAYER) == 0 {
            break;
        }
    }
    run(&mut t, 2.0);
    assert_eq!(front_line(&t), start, "the line falls back with the home");
}

#[test]
fn a_town_keeps_ground_that_the_front_line_has_passed() {
    let mut t = rivals();
    t.teams[RIVAL].growing = false;
    let edge = ivec2(front_line(&t) - 2, t.teams[PLAYER].hearth.y);
    assert!(t.paint(PLAYER, Tool::Path, edge, 1));
    // A block of homes on the other side pushes the line back over the path.
    let homes = ivec2(t.teams[RIVAL].hearth.x - 24, edge.y);
    t.paint(RIVAL, Tool::Home, homes, 15);
    t.villagers.retain(|v| v.team == RIVAL);
    for _ in 0..900 {
        if t.plan.front.side(edge) == Some(RIVAL) {
            break;
        }
        run(&mut t, 1.0);
    }
    assert_eq!(t.plan.front.side(edge), Some(RIVAL));
    assert_eq!(t.plan.owner(edge), Some(PLAYER));
    assert!(!t.paint(RIVAL, Tool::Path, edge + ivec2(1, 0), 1));
    assert!(t.paint(PLAYER, Tool::Erase, edge, 1));
}

#[test]
fn each_team_builds_with_its_own_people_and_stores() {
    let mut t = rivals();
    let far = t.teams[RIVAL].stock;
    let c = t.teams[PLAYER].hearth - ivec2(20, 0);
    t.paint(PLAYER, Tool::Home, c, 9);
    t.villagers.retain(|v| v.team == PLAYER);
    run(&mut t, 1.0);
    assert!(t.work_left_for(PLAYER) > 0);
    for _ in 0..600 {
        if t.work_left_for(PLAYER) == 0 {
            break;
        }
        // Newcomers would soon take the place of the rival's people.
        t.villagers.retain(|v| v.team == PLAYER);
        run(&mut t, 1.0);
    }
    assert_eq!(t.work_left_for(PLAYER), 0);
    assert_eq!(t.homes_of(PLAYER).count(), 1);
    assert_eq!(t.teams[RIVAL].stock, far);
    assert!(
        t.work_left_for(RIVAL) > 0,
        "somebody built the rival's plans"
    );
}

#[test]
fn a_game_against_the_rival_can_be_replayed() {
    let play = || {
        let mut t = Settlement::with_rival(11);
        run(&mut t, 240.0);
        let feet: Vec<_> = t.villagers.iter().map(|v| v.pos).collect();
        (t.teams[RIVAL].stock, feet, t.blueprint.parts.len())
    };
    assert_eq!(play(), play());
}

#[test]
fn soldiers_need_a_wall_and_leave_the_work_to_others() {
    let mut t = town();
    let serving = |t: &Settlement| t.people(PLAYER).filter(|v| v.soldier).count();
    t.teams[PLAYER].soldier_share = 100;
    drag(&mut t, Tool::Wall, 3, ivec2(-20, -4), ivec2(-20, 4));
    run(&mut t, 5.0);
    assert!(!t.has_walls(PLAYER));
    assert_eq!(serving(&t), 0, "a painted wall is not enough");

    // With nobody but soldiers, only the first stretch would get done.
    t.teams[PLAYER].soldier_share = 0;
    finish(&mut t);
    t.teams[PLAYER].soldier_share = 100;
    run(&mut t, 90.0);
    assert_eq!(serving(&t), t.population(PLAYER));
    let posts: Vec<IVec2> = t.teams[PLAYER].posts.iter().map(|p| p.at).collect();
    assert!((1..6).contains(&posts.len()), "too few to hold everyone");
    let on_top = |v: &&voxel_rts::sim::Villager| {
        posts.contains(&v.cell()) && v.pos.y >= t.world.surface(v.cell()) as f32 + 7.0
    };
    assert_eq!(t.people(PLAYER).filter(on_top).count(), posts.len());
    for v in t.people(PLAYER) {
        assert_eq!(v.activity, Activity::Patrol);
        let near = posts.iter().map(|p| (*p - v.cell()).abs().max_element());
        assert!(near.min().unwrap() < 24, "patrols near the wall");
    }

    // Soldiers do not work.
    drag(&mut t, Tool::Home, 9, ivec2(0, -20), ivec2(0, -20));
    run(&mut t, 1.0);
    let (stock, left) = (t.teams[PLAYER].stock, t.work_left());
    run(&mut t, 30.0);
    assert_eq!((t.teams[PLAYER].stock, t.work_left()), (stock, left));

    // Without the wall everyone goes back to work.
    drag(&mut t, Tool::Erase, 9, ivec2(-20, -8), ivec2(-20, 8));
    run(&mut t, 3.0);
    assert_eq!(serving(&t), 0);
    finish(&mut t);
    assert_matches_blueprint(&t);
    // Trees that people were called away from can still be cut.
    let claimed: u32 = t.world.deposits.iter().map(|d| d.claimed).sum();
    assert!(claimed as usize <= t.population(PLAYER), "{claimed} claims");
}

#[test]
fn soldiers_move_to_the_wall_nearest_the_front_line() {
    let mut t = Settlement::with_rival(7);
    t.teams[PLAYER].growing = false;
    t.fires.accidents = false;
    t.teams[PLAYER].soldier_share = 50;
    // Nobody is to leave the wall to shoot across the line.
    aggression(&mut t, 0);
    let hearth = t.teams[PLAYER].hearth;
    // The rival is to the east, so a wall in the west only serves until there is a closer one.
    for (x, side) in [(-20, -1), (18, 1)] {
        drag(&mut t, Tool::Wall, 3, ivec2(x, -6), ivec2(x, 6));
        for _ in 0..600 {
            run(&mut t, 1.0);
            if t.work_left_for(PLAYER) == 0 {
                break;
            }
        }
        run(&mut t, 60.0);
        let guards: Vec<IVec2> = t.people(PLAYER).filter_map(|v| v.post).collect();
        assert!(!guards.is_empty());
        for v in t.people(PLAYER).filter(|v| v.post.is_some()) {
            assert_eq!(Some(v.cell()), v.post);
            assert!((v.cell().x - hearth.x) * side > 10, "{:?}", v.cell());
        }
    }
}

#[test]
fn a_growing_town_leaves_finished_homes_alone() {
    let mut t = Settlement::with_rival(7);
    t.teams[PLAYER].growing = true;
    drag(&mut t, Tool::Path, 3, ivec2(-40, 11), ivec2(30, 11));
    drag(&mut t, Tool::Home, 9, ivec2(-20, 20), ivec2(-20, 20));
    let mut before: Vec<Site> = Vec::new();
    for _ in 0..15 * 60 {
        run(&mut t, 1.0);
        let now = homes(&t);
        for old in &before {
            assert!(
                now.iter().any(|s| s.cells == old.cells && s.level == 1),
                "the home at {} changed",
                old.cells[0]
            );
        }
        before = now;
    }
    for team in [PLAYER, RIVAL] {
        assert!(t.homes_of(team).count() > 3, "team {team} stopped building");
    }
}

/// Two quiet towns, the player's with a wall towards the rival and half its people on it. Soldiers
/// leave whatever is past the front line alone.
fn garrison() -> Settlement {
    let mut t = Settlement::with_rival(7);
    t.teams[PLAYER].growing = false;
    t.teams[RIVAL].growing = false;
    t.fires.accidents = false;
    t.attacks = 0;
    aggression(&mut t, 0);
    drag(&mut t, Tool::Wall, 3, ivec2(18, -6), ivec2(18, 6));
    for _ in 0..600 {
        run(&mut t, 1.0);
        if t.work_left_for(PLAYER) == 0 {
            break;
        }
    }
    t.teams[PLAYER].soldier_share = 50;
    run(&mut t, 40.0);
    assert!(t.people(PLAYER).any(|v| v.soldier));
    t
}

/// A place on the player's wall where a soldier stands.
fn manned_post(t: &Settlement) -> IVec2 {
    let on_it = t.people(PLAYER).filter(|v| t.is_on_wall(v));
    on_it.filter_map(|v| v.post).next().expect("a guard")
}

#[test]
fn soldiers_go_after_builders_on_their_side_and_leave_the_plans() {
    let mut t = garrison();
    // Room for a home on the player's side, some way behind the line.
    let site = ivec2(front_line(&t) - 24, t.teams[PLAYER].hearth.y - 80);
    assert_eq!(t.plan.front.side(site), Some(PLAYER));
    assert!(t.paint(RIVAL, Tool::Home, site, 9));
    let mut fought = false;
    for _ in 0..(180.0 / STEP) as u32 {
        t.tick();
        for v in &t.villagers {
            fought |= matches!(v.activity, Activity::Attack { .. });
            assert!(!v.soldier || t.plan.front.side(v.cell()) != Some(1 - v.team));
        }
    }
    assert!(fought);
    assert_eq!(t.teams[PLAYER].lost, 0);
    assert_eq!(t.plan.owner(site), Some(RIVAL), "the plan is gone");
    // Nothing stays claimed by the dead, and the survivors carry on.
    let claimed: u32 = t.world.deposits.iter().map(|d| d.claimed).sum();
    let gathering = |v: &&voxel_rts::sim::Villager| matches!(v.activity, Activity::Gather { .. });
    assert_eq!(
        claimed as usize,
        t.villagers.iter().filter(gathering).count()
    );
}

#[test]
fn an_attack_kills_some_and_sends_others_running() {
    let mut t = garrison();
    let mut fled = 0;
    for _ in 0..24 {
        // Someone from the rival town turns up below the wall.
        let below = t.teams[PLAYER].posts[0].at + ivec2(12, 0);
        let height = t.world.surface(below) as f32 + 1.0;
        let ready = |v: &voxel_rts::sim::Villager| v.team == RIVAL && v.activity != Activity::Flee;
        let i = t.villagers.iter().position(ready).unwrap();
        let spot = below.as_vec2().extend(height).xzy() + vec3(0.5, 0.0, 0.5);
        let (id, lost) = (t.villagers[i].id, t.teams[RIVAL].lost);
        for _ in 0..(20.0 / STEP) as u32 {
            // They stay where they are, whatever they were up to.
            let i = t.villagers.iter().position(|v| v.id == id).unwrap();
            t.villagers[i].pos = spot;
            t.tick();
            let victim = t.villager(id);
            if victim.is_some_and(|v| v.activity == Activity::Flee) {
                fled += 1;
                break;
            }
            if victim.is_none() {
                assert_eq!(t.teams[RIVAL].lost, lost + 1);
                break;
            }
        }
        // Long enough to get home.
        run(&mut t, 20.0);
        settle(&mut t, RIVAL, 6);
    }
    let lost = t.teams[RIVAL].lost;
    assert!(fled > 2 && lost > 2, "{fled} fled and {lost} died");
    assert_eq!(t.teams[PLAYER].lost, 0);
}

#[test]
fn soldiers_stay_on_their_side_and_leave_what_is_built() {
    let mut t = garrison();
    let line = front_line(&t);
    // Out of everyone's reach, on the rival's own side.
    let far = ivec2(line + 30, t.teams[PLAYER].hearth.y - 80);
    assert!(t.paint(RIVAL, Tool::Home, far, 9));
    run(&mut t, 60.0);
    assert_eq!(t.plan.get(far), Cell::Home);
    assert_eq!(t.teams[RIVAL].lost, 0);

    // Soldiers stand right by this path, but it was finished before there were any.
    let mut t = garrison();
    t.teams[PLAYER].soldier_share = 0;
    let post = t.teams[PLAYER].posts[0].at;
    let path = post + ivec2(9, 0);
    t.paint(RIVAL, Tool::Path, path, 3);
    for _ in 0..300 {
        run(&mut t, 1.0);
        if t.work_left_for(RIVAL) == 0 {
            break;
        }
    }
    t.teams[PLAYER].soldier_share = 50;
    run(&mut t, 30.0);
    assert_eq!(t.plan.get(path), Cell::Path);
}

#[test]
fn nobody_new_comes_until_a_home_has_a_free_bed() {
    let mut t = town();
    assert_eq!(t.beds(PLAYER), 0);
    // The first people stay, but the dead are not replaced while there is nowhere to live.
    run(&mut t, 30.0);
    assert_eq!(t.population(PLAYER), 6);
    t.villagers.truncate(2);
    run(&mut t, 60.0);
    assert_eq!(t.population(PLAYER), 2);
    assert_eq!(t.newcomers_expected(PLAYER), 0);

    drag(&mut t, Tool::Home, 9, ivec2(-20, 20), ivec2(-20, 20));
    finish(&mut t);
    run(&mut t, 60.0);
    assert!(t.beds(PLAYER) > 2, "the home was built");
    assert_eq!(t.population(PLAYER), t.beds(PLAYER));
}

#[test]
fn the_cap_only_limits_who_may_join() {
    let mut t = town();
    let people = t.population(PLAYER);
    // Without homes nobody comes, however high the cap is.
    t.villager_cap = 400;
    run(&mut t, 30.0);
    assert_eq!(t.population(PLAYER), people);

    drag(&mut t, Tool::Home, 15, ivec2(-24, 20), ivec2(-24, 20));
    finish(&mut t);
    run(&mut t, 30.0);
    let more = t.population(PLAYER);
    assert!(people < more && more <= t.beds(PLAYER));

    // Nobody has to leave when it is lowered, but nobody new joins.
    let beds = t.beds(PLAYER);
    t.villager_cap = people;
    run(&mut t, 30.0);
    assert_eq!(t.beds(PLAYER), beds);
    assert_eq!(t.population(PLAYER), more);
}

#[test]
fn soldiers_man_a_wall_across_the_front_line() {
    let mut t = garrison();
    // Off duty until the wall stands, or they might beat the rival before that.
    t.teams[PLAYER].soldier_share = 0;
    run(&mut t, 2.0);
    let at = ivec2(front_line(&t) + 20, t.teams[PLAYER].hearth.y - 60);
    // Homes of the rival's hold the line there, or this wall would push it past itself.
    settle(&mut t, RIVAL, 20);
    let homes = [-13, 0, 13].map(|y| at + ivec2(22, y));
    for c in homes {
        assert!(t.paint(RIVAL, Tool::Home, c, 11));
    }
    let stand = |t: &Settlement| {
        let near = |p: &IVec3| {
            let c = ivec2(p.x, p.z);
            homes.iter().any(|h| (c - *h).abs().max_element() <= 5)
        };
        let mut parts = t.blueprint.parts.iter().filter(|(p, _)| near(p));
        parts.all(|(p, part)| t.world.get(*p) == part.voxel)
    };
    for _ in 0..900 {
        run(&mut t, 1.0);
        if stand(&t) {
            break;
        }
    }
    assert!(stand(&t), "the rival's homes are not finished");
    // One person keeps the rival in the game, without soldiers to go after the builders.
    let last = t.people(RIVAL).next().unwrap().id;
    t.villagers.retain(|v| v.team == PLAYER || v.id == last);
    t.villager_cap = 1;
    for c in stroke(at - ivec2(0, 6), at + ivec2(0, 6)) {
        t.paint(PLAYER, Tool::Wall, c, 3);
    }
    run(&mut t, 1.0);
    assert_eq!(t.plan.front.side(at), Some(RIVAL), "a plan holds no ground");
    for _ in 0..900 {
        if t.work_left_for(PLAYER) == 0 {
            break;
        }
        run(&mut t, 1.0);
    }
    assert_eq!(t.work_left_for(PLAYER), 0);
    t.teams[PLAYER].soldier_share = 50;
    run(&mut t, 90.0);

    // The wall's own ground is the player's, and not a voxel more.
    assert_eq!(t.plan.front.pull_side(at), Some(RIVAL));
    let sites = t
        .blueprint
        .sites
        .iter()
        .filter(|s| s.kind == SiteKind::Wall && s.team == PLAYER);
    let mut walls: Vec<IVec2> = sites.flat_map(|s| s.cells.clone()).collect();
    walls.retain(|c| t.plan.front.pull_side(*c) == Some(RIVAL));
    let mut held: Vec<IVec2> = t.plan.front.cutouts().collect();
    walls.sort_by_key(|c| (c.y, c.x));
    held.sort_by_key(|c| (c.y, c.x));
    assert_eq!(held, walls);

    let on_it = |t: &Settlement| {
        let soldiers = t.people(PLAYER).filter(|v| v.soldier);
        soldiers.filter(|v| walls.contains(&v.cell())).count()
    };
    assert!(on_it(&t) > 0, "nobody went");

    // What is painted beside the wall stays, even with soldiers up there.
    let plan = at + ivec2(9, 0);
    assert!(t.paint(RIVAL, Tool::Path, plan, 1));
    run(&mut t, 2.0);
    assert_eq!(t.plan.get(plan), Cell::Path);

    // They come back once it is gone.
    for c in stroke(at - ivec2(0, 9), at + ivec2(0, 9)) {
        t.paint(PLAYER, Tool::Erase, c, 9);
    }
    run(&mut t, 120.0);
    let front = &t.plan.front;
    assert_eq!(front.cutouts().count(), 0);
    let back = |v: &voxel_rts::sim::Villager| front.side(v.cell()) == Some(PLAYER);
    assert!(t.people(PLAYER).filter(|v| v.soldier).all(back));
}

#[test]
fn soldiers_fill_the_walls_before_anyone_patrols_below() {
    let mut t = garrison();
    // The wall towards the rival is too short for everyone, and this one is much further back.
    drag(&mut t, Tool::Wall, 3, ivec2(-20, -12), ivec2(-20, 12));
    t.teams[PLAYER].soldier_share = 0;
    for _ in 0..600 {
        run(&mut t, 1.0);
        if t.work_left_for(PLAYER) == 0 {
            break;
        }
    }
    let room = t.teams[PLAYER].posts.len();
    assert!(room >= t.population(PLAYER), "room for {room}");
    t.teams[PLAYER].soldier_share = 100;
    run(&mut t, 60.0);
    assert!(t.people(PLAYER).all(|v| t.is_on_wall(v)));
}

#[test]
fn soldiers_on_a_wall_shoot_and_cannot_be_hit() {
    let mut t = garrison();
    let post = manned_post(&t);
    let guard = t.people(PLAYER).find(|v| v.post == Some(post)).unwrap().id;
    let (mut shots, mut hits) = (0, 0);
    for _ in 0..8 {
        // An enemy soldier turns up below the wall and stays there.
        let ready = |v: &voxel_rts::sim::Villager| v.team == RIVAL && v.activity != Activity::Flee;
        let i = t.villagers.iter().position(ready).unwrap();
        let id = t.villagers[i].id;
        let below = post + ivec2(8, 0);
        let spot = vec3(
            below.x as f32 + 0.5,
            t.world.surface(below) as f32 + 1.0,
            below.y as f32 + 0.5,
        );
        for _ in 0..(10.0 / STEP) as u32 {
            let Some(i) = t.villagers.iter().position(|v| v.id == id) else {
                hits += 1;
                break;
            };
            if t.villagers[i].activity == Activity::Flee {
                hits += 1;
                break;
            }
            t.villagers[i].pos = spot;
            t.tick();
            shots += usize::from(t.arrows(0.0).count() > 0);
            assert!(t.is_on_wall(t.villager(guard).unwrap()), "left the wall");
        }
        run(&mut t, 10.0);
        settle(&mut t, RIVAL, 6);
    }
    assert!(shots > 0);
    assert_eq!(hits, 8);
    assert_eq!(t.teams[PLAYER].lost, 0);
}

/// Has the rival's people build a home, with the player's soldiers off duty until it stands.
fn rival_home(t: &mut Settlement, at: IVec2) {
    t.teams[PLAYER].soldier_share = 0;
    run(t, 2.0);
    assert!(t.paint(RIVAL, Tool::Home, at, 9));
    for _ in 0..900 {
        run(t, 1.0);
        let done = |s: &Site| s.team == RIVAL && s.cells.contains(&at);
        let near = |p: &IVec3| (ivec2(p.x, p.z) - at).abs().max_element() <= 4;
        let mut home = t.blueprint.parts.iter().filter(|(p, _)| near(p));
        let built = home.all(|(p, part)| t.world.get(*p) == part.voxel);
        if built && t.homes().any(|(_, s)| done(s)) && t.plan.front.side(at) == Some(RIVAL) {
            return;
        }
    }
    panic!("the home was never finished");
}

#[test]
fn soldiers_burn_down_enemy_homes_on_their_side() {
    let mut t = garrison();
    let at = t.teams[PLAYER].hearth - ivec2(20, 60);
    rival_home(&mut t, at);
    assert_eq!(t.plan.front.pull_side(at), Some(PLAYER));
    t.teams[PLAYER].soldier_share = 50;
    let mut burning = false;
    for _ in 0..300 {
        for _ in 0..30 {
            t.tick();
            burning |= t.arrows(0.0).any(|a| a.2);
        }
        if t.plan.get(at) == Cell::Empty {
            break;
        }
    }
    assert!(burning, "no fire arrows");
    assert_eq!(t.plan.get(at), Cell::Empty, "still there");
    run(&mut t, 5.0);
    let raids = |v: &voxel_rts::sim::Villager| matches!(v.activity, Activity::Raid { .. });
    assert!(!t.villagers.iter().any(raids));
}

#[test]
fn soldiers_burn_down_enemy_fields_in_any_season() {
    std::thread::scope(|s| {
        // Starting while the crops are green, and when there is only the fence.
        for season in [Season::Summer, Season::Winter] {
            s.spawn(move || {
                let mut t = garrison();
                t.teams[PLAYER].soldier_share = 0;
                let at = t.teams[PLAYER].hearth - ivec2(20, 60);
                assert!(t.paint(RIVAL, Tool::Farm, at, 13));
                run(&mut t, 1.0);
                run_to(&mut t, Season::Spring);
                run_to(&mut t, season);
                assert_eq!(t.plan.get(at), Cell::Farm);
                assert_eq!(t.plan.front.pull_side(at), Some(PLAYER));
                let sown = |c: &&voxel_rts::sim::farm::Crop| matches!(c.growth, Growth::Growing(_));
                let crops = t
                    .fields
                    .crops()
                    .filter(|c| (c.bed.cell - at).abs().max_element() < 7);
                assert_eq!(crops.filter(sown).count() > 0, season == Season::Summer);
                // Nobody to go after, and nobody to put the fire out.
                t.villagers.retain(|v| v.team == PLAYER);
                t.teams[PLAYER].soldier_share = 50;
                for _ in 0..300 {
                    run(&mut t, 1.0);
                    if t.plan.get(at) == Cell::Empty {
                        return;
                    }
                }
                panic!("still there in {season:?}");
            });
        }
    });
}

#[test]
fn soldiers_hold_their_fire_beside_their_own_town() {
    let mut t = garrison();
    let at = t.teams[PLAYER].hearth - ivec2(20, 60);
    assert!(t.paint(PLAYER, Tool::Farm, at - ivec2(14, 0), 9));
    rival_home(&mut t, at);
    assert_eq!(t.plan.front.pull_side(at), Some(PLAYER));
    t.teams[PLAYER].soldier_share = 50;
    for _ in 0..60 * 30 {
        t.tick();
        assert!(!t.arrows(0.0).any(|a| a.2));
    }
    assert_eq!(t.plan.get(at), Cell::Home);
}

#[test]
fn soldiers_fight_back_across_the_front_line() {
    let mut t = garrison();
    let mut fought = false;
    for _ in 0..12 {
        let ours = |v: &voxel_rts::sim::Villager| {
            v.team == PLAYER && v.soldier && v.activity == Activity::Patrol
        };
        let Some(i) = t.villagers.iter().position(ours) else {
            run(&mut t, 5.0);
            continue;
        };
        let j = t.villagers.iter().position(|v| v.team == RIVAL).unwrap();
        // They meet in the rival's country, away from any hearth.
        let c = ivec2(front_line(&t) + 30, t.teams[PLAYER].hearth.y - 80);
        let y = t.world.surface(c) as f32 + 1.0;
        t.villagers[i].pos = vec3(c.x as f32 + 0.5, y, c.y as f32 + 0.5);
        t.villagers[j].pos = t.villagers[i].pos + vec3(1.0, 0.0, 0.0);
        let (us, them) = (t.villagers[i].id, t.villagers[j].id);
        t.villagers[j].edits.clear();
        t.villagers[j].activity = Activity::Attack { enemy: us };
        for _ in 0..60 {
            t.tick();
            let me = t.villager(us);
            fought |= me.is_some_and(|v| v.activity == Activity::Attack { enemy: them });
        }
    }
    assert!(fought, "nobody fought back");
}

#[test]
fn aggression_burns_down_homes_past_the_front_line() {
    let mut t = garrison();
    // The line passes this spot while the rival grows.
    let at = t.teams[PLAYER].hearth + ivec2(115, -60);
    rival_home(&mut t, at);
    for _ in 0..600 {
        let cells = |p: &IVec3| (ivec2(p.x, p.z) - at).abs().max_element() <= 4;
        let mut home = t.blueprint.parts.iter().filter(|(p, _)| cells(p));
        if home.all(|(p, part)| t.world.get(*p) == part.voxel) {
            break;
        }
        run(&mut t, 1.0);
    }
    assert_eq!(t.plan.front.pull_side(at), Some(RIVAL));
    t.teams[PLAYER].soldier_share = 50;
    for _ in 0..30 * 30 {
        t.tick();
        assert!(!t.arrows(0.0).any(|a| a.2), "burnt without aggression");
    }

    // It takes effect as soon as the slider moves.
    aggression(&mut t, 100);
    let mut burning = false;
    for _ in 0..300 * 30 {
        // Nobody puts the fire out.
        t.villagers.retain(|v| v.team == PLAYER);
        t.tick();
        burning |= t.arrows(0.0).any(|a| a.2);
        if t.plan.get(at) == Cell::Empty {
            break;
        }
    }
    assert!(burning, "no fire arrows");
    assert_eq!(t.plan.get(at), Cell::Empty, "still there");
}

#[test]
fn soldiers_in_the_red_line_burn_any_home_in_range() {
    let mut t = garrison();
    // Far past the front line, and right beside the rival's first storage.
    let at = t.teams[RIVAL].hearth - ivec2(0, 24);
    rival_home(&mut t, at);
    t.teams[PLAYER].soldier_share = 50;
    run(&mut t, 2.0);
    for c in stroke(at - ivec2(4, 16), at + ivec2(4, -16)) {
        t.paint(PLAYER, Tool::Rally, c, 1);
    }
    run(&mut t, 1.0);
    let in_line = |v: &voxel_rts::sim::Villager| v.rally == Some(v.cell());
    for _ in 0..180 {
        run(&mut t, 1.0);
        if t.people(PLAYER).filter(|v| v.soldier).all(in_line) {
            break;
        }
    }
    assert!(t.people(PLAYER).any(in_line));
    for _ in 0..10 * 30 {
        t.tick();
        assert!(!t.arrows(0.0).any(|a| a.2), "burnt without aggression");
    }
    aggression(&mut t, 1);
    let mut burning = false;
    for _ in 0..300 * 30 {
        // Nobody puts the fire out.
        t.villagers.retain(|v| v.team == PLAYER);
        t.tick();
        burning |= t.arrows(0.0).any(|a| a.2);
        if t.plan.get(at) == Cell::Empty {
            break;
        }
    }
    assert!(burning, "no fire arrows");
    assert_eq!(t.plan.get(at), Cell::Empty, "still there");
}

#[test]
fn soldiers_in_the_red_line_shoot_at_people_and_homes_alike() {
    let mut t = garrison();
    let at = t.teams[PLAYER].hearth - ivec2(20, 60);
    rival_home(&mut t, at);
    t.teams[PLAYER].soldier_share = 50;
    run(&mut t, 2.0);
    for c in stroke(at - ivec2(4, 16), at + ivec2(4, -16)) {
        t.paint(PLAYER, Tool::Rally, c, 1);
    }
    run(&mut t, 60.0);
    aggression(&mut t, 20);
    let before = t.teams[RIVAL].lost;
    let (mut people, mut homes) = (0, 0);
    for _ in 0..30 * 30 {
        // Too far away for a spear.
        let c = at + ivec2(8, 0);
        let y = t.world.surface(c) as f32 + 1.0;
        for v in t.villagers.iter_mut().filter(|v| v.team == RIVAL) {
            v.pos = vec3(c.x as f32 + 0.5, y, c.y as f32 + 0.5);
        }
        t.tick();
        people += usize::from(t.arrows(0.0).any(|a| !a.2));
        homes += usize::from(t.arrows(0.0).any(|a| a.2));
    }
    assert!(people > 0, "nobody shot at people");
    assert!(homes > 0, "nobody shot at the home");
    assert!(t.teams[RIVAL].lost > before);
}

#[test]
fn the_game_goes_on_when_a_town_is_wiped_out() {
    for loser in [PLAYER, RIVAL] {
        let mut t = garrison();
        let hearth = t.teams[loser].hearth;
        t.villagers.retain(|v| v.team != loser);
        t.paint(loser, Tool::Erase, hearth, 41);
        run(&mut t, 120.0);
        assert_eq!(t.plan.get(hearth), Cell::Empty);
        let winner = PLAYER + RIVAL - loser;
        assert!(t.population(winner) > 0);
        // Everyone may stand still for a moment.
        let moved = (0..(10.0 / STEP) as u32).any(|_| {
            t.tick();
            t.people(winner).any(|v| v.pos != v.previous)
        });
        assert!(moved);
    }
}

#[test]
fn the_game_is_won_when_the_last_of_the_rivals_people_dies() {
    let mut t = garrison();
    // A home with free beds would draw newcomers to a town that is still in the game.
    let at = t.teams[RIVAL].hearth + ivec2(20, 0);
    rival_home(&mut t, at);
    t.teams[PLAYER].soldier_share = 50;
    run(&mut t, 40.0);
    assert!(t.beds(RIVAL) > 0, "the rival has no home to refill");
    t.teams[RIVAL].stock.food = 500;
    let last = t.people(RIVAL).next().unwrap().id;
    t.villagers.retain(|v| v.team == PLAYER || v.id == last);
    let below = manned_post(&t) + ivec2(12, 0);
    let height = t.world.surface(below) as f32 + 1.0;
    for _ in 0..(120.0 / STEP) as u32 {
        assert_eq!(t.ending, None);
        // Newcomers would keep the town alive.
        t.villagers.retain(|v| v.team == PLAYER || v.id == last);
        let Some(v) = t.villagers.iter_mut().find(|v| v.id == last) else {
            break;
        };
        // Soldiers let go of whoever runs away, so this one turns back at once.
        if v.activity == Activity::Flee {
            v.activity = Activity::Idle;
        }
        v.pos = below.as_vec2().extend(height).xzy() + vec3(0.5, 0.0, 0.5);
        t.tick();
        if t.ending.is_some() {
            break;
        }
    }
    let ending = t.ending.expect("the game is over");
    assert_eq!(ending.winner, PLAYER);
    assert_eq!(t.newcomers_expected(RIVAL), 0);
    run(&mut t, 60.0);
    assert_eq!(t.population(RIVAL), 0, "somebody moved to a fallen town");
    assert_eq!(t.ending, Some(ending));
}

#[test]
fn soldiers_on_walls_hit_each_other_with_arrows() {
    let mut t = Settlement::with_rival(7);
    t.teams[PLAYER].growing = false;
    t.fires.accidents = false;
    // Two walls facing each other, finished before there are any soldiers.
    let row = t.teams[PLAYER].hearth.y - 60;
    for (team, x) in [(PLAYER, SIZE.x / 2 + 22), (RIVAL, SIZE.x / 2 + 34)] {
        for c in stroke(ivec2(x, row - 6), ivec2(x, row + 6)) {
            t.paint(team, Tool::Wall, c, 3);
        }
    }
    for _ in 0..900 {
        run(&mut t, 1.0);
        if t.has_walls(PLAYER) && t.has_walls(RIVAL) {
            break;
        }
    }
    assert!(t.has_walls(PLAYER) && t.has_walls(RIVAL));
    let (mut us, mut them) = (0, 0);
    // Not all of them stay up there, so it may take a few rounds.
    for _ in 0..10 {
        // Whoever is first on a wall keeps the others off theirs, so everyone starts at the top.
        for team in [PLAYER, RIVAL] {
            let posts: Vec<IVec2> = t.teams[team].posts.iter().map(|p| p.at).collect();
            let people = t.villagers.iter_mut().filter(|v| v.team == team);
            for (v, at) in people.zip(posts) {
                let top = t.world.walk(at).floor as f32 + 1.0;
                v.pos = vec3(at.x as f32 + 0.5, top, at.y as f32 + 0.5);
                v.edits.clear();
                v.activity = Activity::Wander;
                v.soldier = false;
            }
            t.teams[team].soldier_share = 100;
        }
        for _ in 0..30 * 30 {
            let up = |t: &Settlement| -> Vec<(u32, usize)> {
                let up = t.villagers.iter().filter(|v| t.is_on_wall(v));
                up.map(|v| (v.id, v.team)).collect()
            };
            let before = up(&t);
            t.tick();
            for (id, team) in before {
                // Nothing but an arrow makes anyone run from the top of a wall.
                if t.villager(id).is_none_or(|v| v.activity == Activity::Flee) {
                    *(if team == PLAYER { &mut us } else { &mut them }) += 1;
                }
            }
        }
        if us > 0 && them > 0 {
            break;
        }
    }
    assert!(us > 0 && them > 0, "{us} of ours and {them} of theirs hit");
}

/// Plays on, and counts how often someone climbs a finished wall and how often from its front.
fn watch_climbs(t: &mut Settlement, seconds: f32) -> (usize, usize) {
    let (mut backs, mut fronts) = (0, 0);
    for _ in 0..(seconds / STEP) as u32 {
        t.tick();
        for v in &t.villagers {
            let (from, to) = (cell_of(v.previous), v.cell());
            if (from - to).abs().max_element() == 1 {
                let climb = |c: IVec2| t.world.walk(c).floor as i32;
                fronts += usize::from(t.world.is_front(from, to));
                backs += usize::from((climb(from) - climb(to)).abs() > 2);
            }
        }
    }
    (backs - fronts, fronts)
}

fn cell_of(p: bevy::math::Vec3) -> IVec2 {
    ivec2(p.x.floor() as i32, p.z.floor() as i32)
}

#[test]
fn walls_are_climbed_only_from_the_back() {
    let mut t = garrison();
    let hearth = t.teams[PLAYER].hearth;
    // The rival is to the east, so the west is the back. Towers stick out of the wall by a cell.
    let mut seen = 0;
    for y in -5..=5 {
        let at = |x: i32| hearth + ivec2(x, y);
        let is_low = |c: IVec2| t.world.walk(c).floor as i32 <= t.world.surface(c) + 2;
        if is_low(at(20)) && is_low(at(16)) {
            assert!(t.world.is_front(at(20), at(19)));
            assert!(t.world.is_front(at(19), at(20)));
            assert!(!t.world.is_front(at(16), at(17)));
            seen += 1;
        }
    }
    assert!(seen > 3);

    // Soldiers get up and down that way.
    let mut climbs = (0, 0);
    for share in [0, 100, 0, 50] {
        t.teams[PLAYER].soldier_share = share;
        let more = watch_climbs(&mut t, 40.0);
        climbs = (climbs.0 + more.0, climbs.1 + more.1);
    }
    assert!(climbs.0 > 0);
    assert_eq!(climbs.1, 0);

    // Around a whole town, the inside is the back on every side.
    let mut t = town();
    let corners = [
        ivec2(-24, -24),
        ivec2(24, -24),
        ivec2(24, 24),
        ivec2(-24, 24),
    ];
    for i in 0..4 {
        drag(&mut t, Tool::Wall, 3, corners[i], corners[(i + 1) % 4]);
    }
    finish(&mut t);
    run(&mut t, 2.0);
    let hearth = t.teams[PLAYER].hearth;
    for side in [ivec2(1, 0), ivec2(-1, 0), ivec2(0, 1), ivec2(0, -1)] {
        // Beside the middle, where there may be a gate.
        let c = hearth + ivec2(side.y, side.x) * 14 + side * 24;
        assert!(t.world.is_front(c + side * 2, c + side), "{side}");
        assert!(!t.world.is_front(c - side * 2, c - side), "{side}");
    }
}

#[test]
fn soldiers_line_up_on_red_paint_and_go_back_when_it_is_erased() {
    let mut t = garrison();
    let soldiers = t.soldiers_wanted(PLAYER);
    // Well past the front line, and longer than there are soldiers.
    let from = ivec2(front_line(&t) + 30, t.teams[PLAYER].hearth.y - 80);
    for c in stroke(from, from + ivec2(0, 30)) {
        t.paint(PLAYER, Tool::Rally, c, 1);
    }
    let line: Vec<IVec2> = t.teams[PLAYER].rally.iter().map(|s| s.at).collect();
    assert_eq!(line.len(), soldiers);
    assert_eq!(t.rally_room(PLAYER), 0);
    let on_it = |t: &Settlement| {
        let there = line.iter();
        let there = there.filter(|c| t.people(PLAYER).any(|v| v.soldier && v.cell() == **c));
        there.count()
    };
    run(&mut t, 90.0);
    assert_eq!(on_it(&t), soldiers);

    t.erase_rally(PLAYER, from + ivec2(0, 15), 41);
    assert!(t.teams[PLAYER].rally.is_empty());
    run(&mut t, 90.0);
    assert_eq!(on_it(&t), 0);
    assert!(t.people(PLAYER).any(|v| t.is_on_wall(v)));
    let home = |v: &voxel_rts::sim::Villager| t.plan.front.side(v.cell()) == Some(PLAYER);
    assert!(t.people(PLAYER).filter(|v| v.soldier).all(home));
}

/// Plays on, and checks that nobody passes a gate or climbs a front of the other town.
fn watch_gates(t: &mut Settlement, seconds: f32) {
    for _ in 0..(seconds / STEP) as u32 {
        t.tick();
        for v in &t.villagers {
            let (from, to) = (cell_of(v.previous), v.cell());
            let near = (from - to).abs().max_element() == 1;
            assert!(!near || !t.world.is_shut(v.team, from, to), "{from} {to}");
        }
        for g in &t.gates {
            // Whoever walks along the top of the wall needs no door.
            let below = t.people(g.team).filter(|v| v.pos.y < g.top as f32);
            let own = below.map(|v| g.distance(v.pos.xz()));
            let own = own.fold(f32::MAX, f32::min);
            assert!(own > 0.5 || g.open > 0.8, "walked through a shut door");
            assert!(own < 14.0 || g.open <= g.previous, "opened for nobody");
        }
    }
}

#[test]
fn gates_open_only_for_their_own_town() {
    let mut t = Settlement::with_rival(7);
    t.teams[PLAYER].growing = false;
    t.teams[RIVAL].growing = false;
    t.fires.accidents = false;
    t.attacks = 0;
    let corners = [
        ivec2(-24, -24),
        ivec2(24, -24),
        ivec2(24, 24),
        ivec2(-24, 24),
    ];
    for i in 0..4 {
        drag(&mut t, Tool::Wall, 3, corners[i], corners[(i + 1) % 4]);
    }
    for _ in 0..900 {
        run(&mut t, 1.0);
        if t.work_left_for(PLAYER) == 0 {
            break;
        }
    }
    run(&mut t, 2.0);
    let hearth = t.teams[PLAYER].hearth;
    let inside = |c: IVec2| (c - hearth).abs().max_element() < 20;
    // Soldiers never do the work that `put` waits for.
    t.teams[RIVAL].soldier_share = 0;
    run(&mut t, 2.0);
    let guest = t.people(RIVAL).next().unwrap().id;
    let put = |t: &mut Settlement, c: IVec2| {
        // Whoever stands and works has no way left to go.
        while !t.villager(guest).unwrap().working {
            t.tick();
        }
        let y = t.world.walk(c).floor as f32 + 1.0;
        let v = t.villagers.iter_mut().find(|v| v.id == guest).unwrap();
        v.pos = bevy::math::vec3(c.x as f32 + 0.5, y, c.y as f32 + 0.5);
        v.activity = Activity::Idle;
    };

    // From outside they do not get in, though the trees in there are the nearest.
    put(&mut t, hearth + ivec2(0, 34));
    let mut own = 0;
    assert!(!t.gates.is_empty());
    for _ in 0..60 {
        watch_gates(&mut t, 1.0);
        assert!(!inside(t.villager(guest).unwrap().cell()));
        own += t.people(PLAYER).filter(|v| !inside(v.cell())).count();
    }
    assert!(own > 0, "the town's own people are locked in");

    // From inside they climb out.
    put(&mut t, hearth + ivec2(12, 12));
    watch_gates(&mut t, 90.0);
    assert!(!inside(t.villager(guest).unwrap().cell()), "locked in");
}

#[test]
fn soldiers_storm_a_wall_on_their_side_from_behind() {
    let mut t = garrison();
    // Off duty until the wall stands, or they might beat the rival before that.
    t.teams[PLAYER].soldier_share = 0;
    run(&mut t, 2.0);
    let at = ivec2(front_line(&t) + 24, t.teams[PLAYER].hearth.y - 60);
    for c in stroke(at - ivec2(0, 6), at + ivec2(0, 6)) {
        t.paint(PLAYER, Tool::Wall, c, 3);
    }
    let rival = t.teams[RIVAL].hearth;
    for c in stroke(rival + ivec2(-18, -6), rival + ivec2(-18, 6)) {
        t.paint(RIVAL, Tool::Wall, c, 3);
    }
    for _ in 0..900 {
        // The rival never stops building, so do not wait for the rest of its town.
        if t.work_left_for(PLAYER) == 0 && t.has_walls(RIVAL) {
            break;
        }
        run(&mut t, 1.0);
    }
    t.teams[PLAYER].soldier_share = 50;
    run(&mut t, 90.0);
    t.teams[RIVAL].soldier_share = 60;
    // Some were at work near the wall, and have to get away from it first.
    run(&mut t, 30.0);
    let before = t.teams[RIVAL].lost;
    run(&mut t, 60.0);
    assert_eq!(t.teams[RIVAL].lost, before, "they run into the arrows");

    // Now and then a few get behind it.
    let walls: Vec<IVec2> = t.plan.front.cutouts().collect();
    let (mut climbed, mut hit) = (false, false);
    for _ in 0..20 {
        let mut spots = [-6, -4, -2, 0, 2, 4, 6, 8]
            .map(|y| at + ivec2(-5, y))
            .into_iter();
        for v in t.villagers.iter_mut().filter(|v| v.team == RIVAL) {
            // Whoever stands still has no way left to go.
            if v.soldier
                && v.activity == Activity::Patrol
                && v.previous == v.pos
                && let Some(c) = spots.next()
            {
                let y = t.world.walk(c).floor as f32 + 1.0;
                v.pos = vec3(c.x as f32 + 0.5, y, c.y as f32 + 0.5);
                v.activity = Activity::Idle;
            }
        }
        for _ in 0..(15.0 / STEP) as u32 {
            watch_gates(&mut t, STEP);
            climbed |= t.people(RIVAL).any(|v| {
                let c = v.cell();
                walls.contains(&c) && v.pos.y > t.world.surface(c) as f32 + 5.0
            });
            // No arrows reach that far from the rival's own wall, so this takes a spear.
            let runs = |v: &voxel_rts::sim::Villager| v.soldier && v.activity == Activity::Flee;
            hit |= t.teams[PLAYER].lost > 0 || t.people(PLAYER).any(runs);
        }
        if climbed && hit {
            return;
        }
    }
    panic!("climbed: {climbed}, hit: {hit}");
}

#[test]
fn soldiers_who_line_up_behind_a_wall_storm_it() {
    let mut t = garrison();
    let at = ivec2(front_line(&t) + 24, t.teams[PLAYER].hearth.y - 60);
    for c in stroke(at - ivec2(0, 6), at + ivec2(0, 6)) {
        t.paint(RIVAL, Tool::Wall, c, 3);
    }
    for _ in 0..900 {
        if t.work_left_for(RIVAL) == 0 {
            break;
        }
        run(&mut t, 1.0);
    }
    t.teams[RIVAL].soldier_share = 10;
    run(&mut t, 90.0);
    assert!(t.people(RIVAL).any(|v| t.is_on_wall(v)));
    t.teams[PLAYER].soldier_share = 100;
    run(&mut t, 2.0);
    // The rival's own side is the back.
    for c in stroke(at + ivec2(6, -6), at + ivec2(6, 6)) {
        t.paint(PLAYER, Tool::Rally, c, 1);
    }
    run(&mut t, 1.0);
    // Skips the long march under the arrows of the wall.
    for v in &mut t.villagers {
        if let Some(c) = v.rally {
            let y = t.world.walk(c).floor as f32 + 1.0;
            v.pos = vec3(c.x as f32 + 0.5, y, c.y as f32 + 0.5);
            v.activity = Activity::Wander;
        }
    }
    let mut climbed = false;
    for _ in 0..(30.0 / STEP) as u32 {
        t.tick();
        climbed |= t.people(PLAYER).any(|v| {
            let c = v.cell();
            (c - at).abs().cmple(ivec2(2, 9)).all() && v.pos.y > t.world.surface(c) as f32 + 5.0
        });
    }
    assert!(climbed);
}

/// Two growing towns, the rival's large enough for soldiers. Returns once it sends some out.
fn invasion() -> Settlement {
    let mut t = Settlement::with_rival(7);
    t.teams[PLAYER].growing = false;
    t.fires.accidents = false;
    t.attacks = 100;
    drag(&mut t, Tool::Home, 9, ivec2(20, 0), ivec2(20, 0));
    settle(&mut t, RIVAL, 20);
    t.teams[RIVAL].stock.stone = 200;
    for _ in 0..900 {
        run(&mut t, 1.0);
        if t.attackers(RIVAL) > 0 {
            return t;
        }
    }
    panic!("the rival never attacked");
}

#[test]
fn the_rival_attacks_and_goes_home_again() {
    let mut t = invasion();
    let mut burning = false;
    for _ in 0..400 * 30 {
        t.tick();
        burning |= t.arrows(0.0).any(|a| a.2);
        if t.attackers(RIVAL) == 0 {
            break;
        }
    }
    assert!(burning, "no fire arrows");
    assert_eq!(t.attackers(RIVAL), 0, "it never ends");
    assert!(t.teams[RIVAL].rally.is_empty());
}

#[test]
fn turning_attacks_off_calls_the_soldiers_back() {
    let mut t = invasion();
    t.attacks = 0;
    run(&mut t, 1.0);
    assert!(t.teams[RIVAL].rally.is_empty());
    for _ in 0..300 {
        run(&mut t, 1.0);
        assert_eq!(t.attackers(RIVAL), 0);
    }
}

/// Has the rival finish a wall with a gate, with the player's soldiers off duty until it stands.
fn rival_gate(t: &mut Settlement, at: IVec2) {
    t.teams[PLAYER].soldier_share = 0;
    settle(t, RIVAL, 20);
    // Homes go first.
    for _ in 0..2400 {
        t.teams[RIVAL].stock.stone = 200;
        run(t, 1.0);
        let near = |g: &Gate| g.team == RIVAL && g.distance(at.as_vec2()) < 3.0;
        if t.gates.iter().any(near) {
            return;
        }
    }
    panic!("the gate was never finished");
}

#[test]
fn burnt_doors_let_the_enemy_through_until_they_are_repaired() {
    let mut t = garrison();
    // A wall on the player's side, with a gate in the middle.
    let at = t.teams[PLAYER].hearth - ivec2(20, 60);
    for c in stroke(at - ivec2(0, 8), at + ivec2(0, 8)) {
        t.paint(RIVAL, Tool::Wall, c, 3);
    }
    for c in stroke(at - ivec2(5, 0), at + ivec2(5, 0)) {
        t.paint(RIVAL, Tool::Path, c, 3);
    }
    rival_gate(&mut t, at);
    let (outside, edge) = (at + ivec2(2, 0), at + ivec2(1, 0));
    let hung = |t: &Settlement| t.gates.iter().filter(|g| g.team == RIVAL).count();
    assert_eq!(hung(&t), 1);
    assert!(t.world.is_shut(PLAYER, outside, edge));

    aggression(&mut t, 100);
    t.teams[PLAYER].soldier_share = 50;
    for _ in 0..300 {
        run(&mut t, 1.0);
        if t.world.is_breached(at) {
            break;
        }
    }
    assert!(t.world.is_breached(at), "the doors never burnt");
    assert_eq!(hung(&t), 0);
    assert!(!t.world.is_shut(PLAYER, outside, edge));

    // It stays in the plan, and the rival's people hang new ones.
    t.teams[PLAYER].soldier_share = 0;
    settle(&mut t, RIVAL, 6);
    for _ in 0..180 {
        run(&mut t, 1.0);
        if !t.world.is_breached(at) {
            break;
        }
    }
    assert_eq!(t.plan.get(at), Cell::Gate);
    assert_eq!(hung(&t), 1, "nobody repaired it");
    assert!(t.world.is_shut(PLAYER, outside, edge));
}

#[test]
fn soldiers_get_into_a_ring_wall_through_a_burnt_gate() {
    let mut t = garrison();
    let middle = t.teams[PLAYER].hearth - ivec2(20, 60);
    let corners = [ivec2(-9, -9), ivec2(9, -9), ivec2(9, 9), ivec2(-9, 9)];
    for i in 0..4 {
        for c in stroke(middle + corners[i], middle + corners[(i + 1) % 4]) {
            t.paint(RIVAL, Tool::Wall, c, 3);
        }
    }
    for c in stroke(middle - ivec2(14, 0), middle - ivec2(5, 0)) {
        t.paint(RIVAL, Tool::Path, c, 3);
    }
    let gate = middle - ivec2(9, 0);
    rival_gate(&mut t, gate);
    assert_eq!(t.plan.get(gate), Cell::Gate);
    t.villagers.retain(|v| v.team == PLAYER);
    settle(&mut t, PLAYER, 12);
    aggression(&mut t, 1);
    t.teams[PLAYER].soldier_share = 50;
    run(&mut t, 2.0);

    // From a red line in front of the gate they burn the doors, but do not go in by themselves.
    let inside = |t: &Settlement| {
        let within = |c: IVec2| (c - middle).abs().max_element() < 7;
        t.people(PLAYER).any(|v| within(v.cell()))
    };
    let line = gate - ivec2(10, 0);
    for c in stroke(line - ivec2(0, 8), line + ivec2(0, 8)) {
        t.paint(PLAYER, Tool::Rally, c, 1);
    }
    for _ in 0..300 {
        run(&mut t, 1.0);
        assert!(!inside(&t));
        if t.world.is_breached(gate) {
            break;
        }
    }
    assert!(t.world.is_breached(gate), "the doors never burnt");

    // They do once the line is painted behind it.
    t.erase_rally(PLAYER, line, 41);
    for c in stroke(middle - ivec2(0, 6), middle + ivec2(0, 6)) {
        t.paint(PLAYER, Tool::Rally, c, 1);
    }
    run(&mut t, 60.0);
    assert!(inside(&t), "nobody went in");
}

#[test]
fn paint_counts_as_unfinished_during_a_pause_and_under_trees() {
    let mut t = town();
    let tree = t
        .world
        .deposits
        .iter()
        .find(|d| d.material == Material::Wood);
    let c = tree.expect("a tree").cell;
    t.paint(PLAYER, Tool::Path, c, 3);
    t.catch_up(0.2);
    let shown = t.unfinished_cells(PLAYER);
    for x in -1..=1 {
        for z in -1..=1 {
            assert!(shown.contains(&(c + ivec2(x, z))));
        }
    }
}

#[test]
fn the_brush_reaches_only_what_it_would_paint() {
    let t = town();
    let lake = voxel_rts::sim::all_cells().find(|c| t.world.is_water(*c));
    let lake = lake.expect("a lake");
    assert!(!t.brush_reach(PLAYER, Tool::Home, lake, 5).contains(&lake));
    let dry = t.teams[PLAYER].hearth + ivec2(20, 0);
    assert!(t.brush_reach(PLAYER, Tool::Home, dry, 5).contains(&dry));
    // Without soldiers there is no red paint.
    assert!(t.brush_reach(PLAYER, Tool::Rally, dry, 5).is_empty());
}
