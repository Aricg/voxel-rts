//! Two people play over a server, all on this computer and without a window.

use std::net::TcpListener;
use std::thread::sleep;
use std::time::{Duration, Instant};

use bevy::math::{IVec2, ivec2};
use voxel_relay::Server;
use voxel_rts::online::Session;
use voxel_rts::sim::plan::Tool;
use voxel_rts::sim::{Order, PLAYER, RIVAL, Settlement};

struct Player {
    session: Session,
    town: Settlement,
    owed: f32,
    steps: u32,
}

impl Player {
    fn join(server: &Server, room: &str) -> Self {
        let (session, seed) = Session::join(&server.address().to_string(), room).unwrap();
        Self {
            session,
            town: Settlement::versus(seed),
            owed: 0.0,
            steps: 0,
        }
    }

    fn frame(&mut self, seconds: f32) {
        if let Some(seed) = self.session.receive() {
            self.town = Settlement::versus(seed);
            self.steps = 0;
        }
        self.steps += self.session.play(&mut self.town, seconds, &mut self.owed);
    }

    fn paint(&self, tool: Tool, size: i32, from: IVec2, to: IVec2) {
        let hearth = self.town.teams[self.session.seat].hearth;
        self.session.order(Order::Paint {
            tool,
            from: hearth + from,
            to: hearth + to,
            size,
        });
    }
}

fn server() -> Server {
    Server::start(TcpListener::bind("127.0.0.1:0").unwrap()).unwrap()
}

/// Draws frames for everyone until something is so.
fn until(players: &mut [&mut Player], what: &str, done: impl Fn(&[&mut Player]) -> bool) {
    let begun = Instant::now();
    while !done(players) {
        assert!(begun.elapsed() < Duration::from_secs(30), "never: {what}");
        sleep(Duration::from_millis(8));
        for p in &mut *players {
            p.frame(0.008);
        }
    }
}

/// Stops the clock, lets everyone finish the turns they have, and compares the games.
fn assert_same(a: &mut Player, b: &mut Player) {
    a.session.pause(true);
    until(&mut [a, b], "a pause", |p| {
        p.iter().all(|p| p.session.state.paused) && p[0].steps == p[1].steps
    });
    assert_eq!(a.town.checksum(), b.town.checksum());
    assert!(!a.session.diverged && !b.session.diverged);
    a.session.pause(false);
    until(&mut [a, b], "the game goes on", |p| {
        p.iter().all(|p| !p.session.state.paused)
    });
}

/// Both paint a street with homes, and one of them a wall.
fn begin(a: &mut Player, b: &mut Player) {
    a.session.set_speed(5);
    for p in [&*a, &*b] {
        p.paint(Tool::Path, 3, ivec2(-30, 11), ivec2(30, 11));
        p.paint(Tool::Home, 9, ivec2(-20, 20), ivec2(-10, 20));
    }
    b.paint(Tool::Wall, 3, ivec2(-40, -10), ivec2(-40, 10));
    b.session.order(Order::Aggression(60));
}

#[test]
fn both_players_see_the_same_game() {
    let server = server();
    let (mut a, mut b) = (Player::join(&server, "same"), Player::join(&server, "same"));
    assert_eq!((a.session.seat, b.session.seat), (PLAYER, RIVAL));
    begin(&mut a, &mut b);
    // Long enough for them to compare notes a few times.
    until(&mut [&mut a, &mut b], "a minute of play", |p| {
        p.iter().all(|p| p.steps > 1800)
    });
    for team in [PLAYER, RIVAL] {
        assert!(
            a.town.homes_of(team).count() > 0,
            "team {team} built nothing"
        );
    }
    assert_eq!(b.town.teams[RIVAL].aggression, 60);
    assert_same(&mut a, &mut b);
}

#[test]
fn a_game_survives_a_broken_connection_and_a_restart() {
    let server = server();
    let (mut a, mut b) = (Player::join(&server, "back"), Player::join(&server, "back"));
    begin(&mut a, &mut b);
    until(&mut [&mut a, &mut b], "a start", |p| {
        p.iter().all(|p| p.steps > 600)
    });
    server.hang_up();
    until(&mut [&mut a, &mut b], "a break", |p| {
        p.iter().all(|p| p.session.lost)
    });
    let before = a.steps;
    until(&mut [&mut a, &mut b], "both are back", |p| {
        p.iter().all(|p| !p.session.lost && p.steps > before + 300)
    });
    assert_eq!((a.session.seat, b.session.seat), (PLAYER, RIVAL));
    assert_same(&mut a, &mut b);
    // One of them closes the game, and starts it again.
    drop(b);
    until(&mut [&mut a], "waiting for the other", |p| {
        p[0].session.state.waiting
    });
    let mut b = Player::join(&server, "back");
    assert_eq!(b.session.seat, RIVAL);
    let before = a.steps;
    until(&mut [&mut a, &mut b], "catching up", |p| {
        p.iter().all(|p| p.steps > before + 300)
    });
    assert_same(&mut a, &mut b);
}

#[test]
fn a_new_game_begins_for_both() {
    let server = server();
    let (mut a, mut b) = (Player::join(&server, "new"), Player::join(&server, "new"));
    begin(&mut a, &mut b);
    until(&mut [&mut a, &mut b], "a start", |p| {
        p.iter().all(|p| p.steps > 300)
    });
    a.session.new_game();
    until(&mut [&mut a, &mut b], "a new map", |p| {
        p.iter().all(|p| p.steps < 100)
    });
    until(&mut [&mut a, &mut b], "a new game", |p| {
        p.iter().all(|p| p.steps > 100)
    });
    assert_eq!(a.town.homes().count(), 0);
    assert_same(&mut a, &mut b);
}

#[test]
fn a_difference_is_noticed() {
    let server = server();
    let (mut a, mut b) = (Player::join(&server, "bad"), Player::join(&server, "bad"));
    begin(&mut a, &mut b);
    b.town.teams[PLAYER].stock.wood += 1;
    until(&mut [&mut a, &mut b], "a difference", |p| {
        p.iter().all(|p| p.session.diverged)
    });
}

#[test]
fn a_bare_address_is_refused() {
    for address in [
        "203.0.113.5",
        "203.0.113.5:80",
        "203.0.113.5/game",
        "[2001:db8::5]",
        "2001:db8::5",
    ] {
        let why = Session::join(address, "bare").err().unwrap();
        assert!(why.starts_with("Join by the server's host name"), "{why}");
    }
}

/// Fights, fires and raids included, which take a while to come about.
#[test]
fn the_same_orders_always_make_the_same_game() {
    let play = || {
        let mut t = Settlement::with_rival(7);
        t.attacks = 100;
        t.teams[PLAYER].growing = true;
        let c = t.teams[PLAYER].hearth;
        let mut paint = |tool, size, from: IVec2, to: IVec2| {
            let (from, to) = (c + from, c + to);
            t.obey(
                PLAYER,
                Order::Paint {
                    tool,
                    from,
                    to,
                    size,
                },
            );
        };
        paint(Tool::Path, 3, ivec2(-40, 11), ivec2(30, 11));
        paint(Tool::Home, 9, ivec2(-20, 20), ivec2(-20, 20));
        paint(Tool::Wall, 3, ivec2(40, -12), ivec2(40, 24));
        t.obey(PLAYER, Order::Soldiers(20));
        let mut sums = Vec::new();
        for step in 1..=25 * 60 * 30 {
            t.tick();
            if step % 1800 == 0 {
                sums.push(t.checksum());
            }
        }
        (sums, t.teams[PLAYER].lost + t.teams[RIVAL].lost)
    };
    let other = std::thread::spawn(play);
    let (sums, lost) = play();
    assert!(lost > 0, "nobody fought");
    assert_eq!((sums, lost), other.join().unwrap());
}
