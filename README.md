# Voxel RTS

Paint paths, homes, storage, fields and walls on a voxel landscape, and a crowd of two-voxel-tall villagers builds
the town to match, while a rival town grows on the other side of the lake. Written in Rust with [Bevy](https://bevy.org).

![A walled town in autumn, with soldiers on the walls, homes with thatched and tiled roofs, and a field outside](docs/town.png)

## Run it

You need Rust 1.97.1 or newer (`rustup update stable`). On a Mac you also need the Xcode command
line tools (`xcode-select --install`).

```sh
cargo run                       # your meadow, with a rival across the lake
cargo run -- --solo             # a map to yourself
cargo run -- --demo --skip 600  # a village after ten minutes
cargo run -- --demo --skip 600 --bench 8  # measure the frame rate, then quit
cargo run -- --demo --skip 1080 --fire 15  # the same, with a house on fire
cargo run -- --demo --skip 600 --soldiers 30  # the same, with soldiers on the walls
cargo run -- --join voxel.example  # against another person, see below
cargo test --workspace          # building rules, villagers and multiplayer, without a window
cargo run --example growth      # how the two towns develop, as numbers
cargo run --example war         # how the rival's attacks go, as numbers
```

The first build compiles the engine and takes several minutes. Later builds take seconds.

## Controls

| Input | Does |
| --- | --- |
| Click, then click again | Lay a path in a straight line. Each further click adds a line from there |
| Click the end again, right-click or Esc | End the path. Dragging lays a single line and ends it too |
| Left-drag | Paint everything else |
| First slider, top left | Share people out between workers and soldiers |
| Second slider, top left | How far past the front line your soldiers attack |
| Third slider, top left | How often and how strongly the rival attacks |
| Fourth slider, top left | Most people per town, to find out when the game slows down |
| 1, 2, 3, 4, 5, 6, 7, 8 | Path, homes, storage, farm, walls, fire, erase, rally |
| [ and ] | Brush size |
| WASD or arrows | Move |
| Q, E or right-drag | Turn |
| Scroll or pinch | Zoom |
| Space, F | Pause, change speed |
| G | Turn the town's own growth on or off. It starts off, so only what you paint gets built |
| H | Turn accidental fires on or off |

## Playing against another person

Both of you join the same room on a server. The first to come leads the blue town and the second the
red one, and the game starts once both are there.

```sh
cargo run --release -- --join voxel.example --room teapot
```

Use the server's host name; its bare IP address is refused. `voxel.example` stands for the name whoever
runs the server gave you, which may end in a path, as in `example.com/game`. If it is not a public name,
each of you first adds it to the hosts file (`/etc/hosts`, or `C:\Windows\System32\drivers\etc\hosts` on
Windows), with the address of the server:

```
203.0.113.5  voxel.example
```

Without `--room` you meet in the room `main`. Anyone who knows the server and the room can take a free
seat, so pick a name that others will not guess. Nothing is encrypted.

It plays like the game against the computer, with these differences:

- Pause and speed count for both of you, and so do **Max people** and accidental fires.
- What you paint shows up a moment later, once the server has passed it on.
- If somebody's connection breaks or their computer cannot keep up, the game waits for them.
  Whoever closed the game can join the same room again within an hour and carry on.
- **New game** starts a new map for both.

Both of you need the same version of the source code and of Rust. Each computer works out the whole game
by itself from what the two of you do, and the server refuses versions that would not agree. If they
ever disagree anyway, it says "Out of sync".

### The server

It only passes messages on and knows nothing about the game, so the smallest server will do. It is a
package of its own that needs nothing but Rust, and compiles in seconds:

```sh
cargo build --release -p voxel-relay
target/release/voxel-relay               # listens on 127.0.0.1:7878
target/release/voxel-relay 0.0.0.0:7878  # also for other computers, without Nginx
```

To try it on one computer, join `localhost:7878` twice.

On a real server it sits behind Nginx on port 80, which it can share with websites: a game starts with
an ordinary HTTP upgrade request for the host name you joined by. `relay/nginx.conf` answers only to
`voxel.example`: put a name there that others will not guess, and keep it out of public places. With
systemd:

```sh
sudo install target/release/voxel-relay /usr/local/bin/
sudo install -m 644 relay/voxel-relay.service /etc/systemd/system/
sudo systemctl enable --now voxel-relay
sudo install -m 644 relay/nginx.conf /etc/nginx/sites-available/voxel
sudo ln -s ../sites-available/voxel /etc/nginx/sites-enabled/voxel
sudo nginx -t && sudo systemctl reload nginx
```

## The map

The map is 512 by 512 voxels. The two towns start 256 voxels apart with the lake between them. The
land is gentle for about 90 voxels around each town and slowly turns to hills further out. Zoom all
the way out to see nearly the whole map at once.

## Paint

What you paint stays tinted and outlined until it is built. The tint lies on top of snow, shines
faintly through trees and buildings, and appears during a pause too.

## Building over things

Whatever you paint last takes over. A path through a house cuts it in two, and a wall, field, storage or
home replaces what it covers. Any strip of a house narrower than five voxels turns into garden. The
one exception is a path and a wall that cross: they make a gate.

Villagers take the old building apart and carry its wood and stone back to storage. You get back
what it cost, also when you erase it. Burnt parts and crops are lost.

## What the town needs

The panel in the top left shows what your town has out of what it needs. A line turns orange where it
falls short.

- **Villagers 14/20**: people, and how many your homes have room for. A home counts once most of it
  stands. The first six people are there from the start and stay without a home, but nobody new comes
  until your homes have more room than you have people. The first number turns red when the town is at
  the **Max people** limit.
- **Working 12/14**: workers with something to do, out of all of them. Soldiers are not counted. It
  turns orange when people are idle although there is still something to build.
- **Wood 75/118** and **Stone 58/64**: what is in storage, and what it takes to finish everything
  still to be built. Town walls add 8 to each, because wall builders always leave that much for
  homes. Material that builders have already taken out is not counted.
- **Food 40/3 +6**: what is in storage, how much must be there before anyone new joins, and how
  many more people will move in with the food and homes there are now. The first twelve people find
  their own food, and everyone after that needs a little over a season's worth in store.

At most about three people of a town gather, build, farm, fetch water or put out flames in the same spot.
The others look for room a little further along, and soldiers without a place on a wall spread out too.

When wood or stone runs low, people fetch it before they clear trees and boulders off building sites.

## How many people the game can take

A town holds up to 80 people. The **Max people** slider raises that limit for both towns, up to 2,000.
It only sets the limit: people still arrive one at a time, and only with free homes and enough food.
Nobody leaves when you lower it, but nobody new joins until there is room again.

While it is raised, a line below shows the frame rate, the slowest frame of the last half second, and
how much of the time goes to the simulation. If the frame rate drops while that share is low, drawing
is what is slow.

## Soldiers

The slider is greyed out until your people have finished their first stretch of wall. It starts at
0%, with everyone a worker. Moving it turns that share of your people into soldiers, and moving it
back returns them to work. Someone who is building, farming or carrying a load finishes that first.
The share also holds as the town grows. If every wall is lost, soldiers go back to work until one
stands again.

Soldiers first man every finished wall of yours across the front line, then the walls on your own side,
the nearest to the line first. When the line moves, they move with it. Only when every wall is full do
the rest patrol along the foot of the walls on your own side. Soldiers do not gather, build or farm, but
still run for water when there is a fire.

A finished town wall can be climbed, up or down, only at its back: the side facing away from the front
line. If the wall runs towards the line, the back is the side
nearer to its town's first storage, and if it goes all the way around the town, it is the inside. The
ends of a wall cannot be climbed. Somebody with no other way at all may still climb the front of
their own town's walls.

Gates have doors with a stripe in their town's colour. They swing open when somebody from that town
comes within six voxels and shut behind them. The other town cannot pass, not even while they stand
open, and can never climb the front. The doors take one unit of wood
and burn. Once half of them is gone the rest falls, and anyone can walk through until they are whole
again. They always stay in the plan: workers repair a gate without doors before anything else except
fighting fires. Whoever
gets behind a wall can climb it, and can always climb down the front to get away. People take no work
that a wall keeps them from, and drop what they are doing if one shuts them out.

Soldiers attack anyone from the other town who is on their side of the front line, soldiers included,
and never cross it themselves except to reach one of your own walls. On the way there the other town's
soldiers may attack them, and they fight back.

The **Aggression** slider sets how many voxels past the front line your soldiers attack, from 0 to 100. It
starts at 20 and takes effect at once. The rival has its own, which stays at 20. Within that distance they shoot at people
and set homes, storage and fields on fire, without crossing the line: they walk up to it and shoot
from there.
Arrows fly 16 voxels plus the aggression, so they reach that far, and soldiers on a wall make use of
that too. At 0 soldiers keep to their own side, apart from those on a wall, as described below.

On top of a wall a soldier can be hit only by arrows from another wall, half of which the battlements
stop, and by enemies who have climbed up. Soldiers who come within ten voxels of someone on a wall
storm it if they can get behind it, on their own side of the front line or from a rally line. Those on
top fight back with spears, and shoot at anyone from the other town who is below and within 16 voxels,
on either side of the front line, once every two and a half seconds. An arrow kills or sends running
with the same odds as a spear.

The two nearest soldiers go after each intruder. A blow either kills or sends the victim running home,
with even odds. Whoever runs drops their load and is let go. Someone else takes over the work of the
dead, and newcomers replace them while there are homes and food.

Soldiers also burn down the other town's homes, storage, fields and gate doors on their own side of the line. Those on a
wall within 16 voxels shoot fire arrows from there, and otherwise two walk up and do it. Once fire
arrows have hit a building and three quarters of what burns is gone, the rest is erased, so it is not
rebuilt. A field is erased once three quarters of both its fence and its crops are gone. Nothing else erases what a town has painted, however near the soldiers are.

Unless the aggression is 0, soldiers who stand guard or hold a rally line also shoot fire arrows at any
home, storage, field or gate door in range of where they are, however far past the line it is. They shoot at people in
range too. Each shot is partly luck: other soldiers are twice as likely to be picked as
villagers, and villagers or gate doors three times as likely as buildings and fields. Whoever attacks a soldier comes first.

They hold their fire within eight voxels of your own homes, storage and fields, but trees may still
carry a fire further. Of a town wall only the doors, the beams above them and the flags burn.

Nothing is protected, not even the storage a town began with, so a town can be wiped out.

## The rally line

Paint with the red **Rally** brush and your soldiers line up on it, on either side of the front line.
You have one voxel of paint for each soldier, and the panel shows how much is used. It goes on open
ground, paths and your own walls, thinned out where a wide brush would pack soldiers together, but not on water, in homes or on the other town's walls. Soldiers left
over keep to the walls. If a soldier dies the paint stays, and the next one fills the gap.

Those in the line attack anyone from the other town within ten voxels of their place, then return to
it. They do not leave it for fires or raids, but shoot fire arrows at buildings from where they stand.

Erase the paint and they go back to the walls. A stroke of the eraser that begins on red takes off only
red, so the buildings beside it are safe.

## The rival

You lead the blue town in the west and the computer leads the red one in the east. Each has its own
villagers, stores and buildings, and both cut the same trees and boulders.

You can build on either side of the front line, but never within four voxels of the other town's
ground. The brush preview turns black where you cannot paint. The fire brush only works on your own
side and on ground you painted, but the wind may still carry a fire across. Towns that grow by
themselves, the rival's included, look for room on their own side.

To a site far from any storage, builders bring up to five loads at once, wood and stone together, so
they do not cross the map for every voxel.

The rival paints with the same brushes as you. Every six seconds it follows the first of these rules
that applies:

1. No street yet: paint one past the storage.
2. Too few fields for its people: paint a field.
3. A field that nothing leads to: paint a path to it.
4. Homes are full: paint another by a street, or a new street if there is no room.
5. Storage is full: paint another.
6. A dozen people or more and stone to spare, unless attacks are off: paint a short stretch of wall
   towards you, for its first soldiers. This comes before homes.
7. Two dozen people or more and stone to spare: paint a wall around the town.

Once it has a wall, a fifth of its people are soldiers. Its workers never cross the front line, but
its soldiers do when they attack.

It attacks with a rally line, like yours but not shown. It calls up more soldiers, leaves about a
quarter of them at home, and gathers the rest some 45 voxels from your nearest building. Then they
move up and burn it, or the doors of a gate if that is nearer, and go on to the next. They go home when more than half
have died or run, or when time is up. The panel shows how many are coming.

The first attack comes 12 to 16 minutes into a game, with up to four soldiers for a little over a
minute. Each later one may bring two more and last 45 seconds longer, up to five minutes.

The **Rival raids** slider sets how often they come and how many are called up. It starts at 50%,
which leaves five minutes between attacks. At 100% it is two minutes, and at 0 there are none, and those
under way turn back.

## Winning and losing

You win when the rival has no people left, and lose when you have none. The game pauses and shows how
long it took and how many died. **New game** starts on a new map and keeps your sliders, except for
the share of soldiers. **Keep playing** or **Look around** closes the message. Nobody moves to a town
that has fallen, even if it still has homes. With `--solo` there is no end.

## The front line

The white line on the ground is where the pull of the two towns balances, an idea and a curve taken
from TacticalBlocksMk2. Every voxel of wood in a standing home, storage or town wall pulls with a weight
of 1 and every voxel of stone with 2. The pull is strongest close by and fades with distance, first
as `(1 - distance / 256)²` and further out along a tail that never quite reaches zero. Adding up
each town's pull gives every spot on the map to the stronger one.

So the line moves about once a second as buildings go up, burn or come down. Plans, paths, fields,
stores and people do not count. Ground you painted before the line passed over it stays yours, and
your people still finish and repair what is there.

A finished home, storage or town wall belongs to whoever built it, wherever the line is. It cuts a hole
exactly as big as itself out of the other town's side, with a white outline around it. A damaged one
keeps its hole wherever at least half of it still stands.

## The year

A season lasts two minutes and the game starts in early spring. Crops are sown from the thaw until
midsummer and stop growing in winter, trees grow back outside winter, and snow slows everyone down
except on paths.

In autumn most of the town turns out to bring the harvest in, and it piles up in storage. The
first twelve people can forage. Everyone after that eats from the stores, and nobody new moves in
unless there is food to spare. A growing town lays out fields of its own when it needs them. It also adds
new homes, but it never changes one that is already there, so homes stay one storey high.

## Fire

Wood, thatch, crops and trees burn, and sparks carry fire downwind over small gaps. Stone does
not burn, and sparks cannot pass a town wall that stands higher than the flames. When a fire near
the town is noticed, up to three quarters of the villagers run for water, from the well in the first
storage or from the lake. Nobody dies in a fire, and burnt buildings are rebuilt
unless soldiers of the other town cleared them away.

Some summers lightning strikes a tree, and in autumn or winter a chimney may set a roof alight.

## Things to try

- Paint two homes close together, then paint across the gap. They become one building.
- Lay a path up to a house, then another straight through it.
- Lay a path over the lake.
- Paint a field, then lay a path through it. The fence opens along the lane.
- Drag a wall across a street, or a street through a wall. Either way it gets a gate.
- Close a ring of wall with no street through it.
- Set light to a thatched roof, with and without a street between it and its neighbour.
- Erase part of a house, or a strip the town should leave alone.

## Where things are

| File | Holds |
| --- | --- |
| `src/sim/world.rs` | Terrain, trees, boulders and the walkable surface |
| `src/sim/plan.rs` | What has been painted, and by whom |
| `src/sim/blueprint.rs` | The building rules: plan in, voxels out |
| `src/sim/mod.rs` | The settlement: compares blueprint and world, and queues the work |
| `src/sim/wall.rs` | Town walls, towers and gates |
| `src/sim/gate.rs` | The doors in gates, and who they open for |
| `src/sim/farm.rs` | Crops and field work |
| `src/sim/fire.rs` | How fire spreads, and the bucket brigade |
| `src/sim/season.rs` | The calendar and what it changes |
| `src/sim/villager.rs`, `route.rs` | Jobs and path finding |
| `src/sim/climb.rs` | Which side of a wall is its back |
| `src/sim/soldiers.rs` | Who serves as a soldier, and which walls they stand on |
| `src/sim/rally.rs` | The red line that soldiers form up on |
| `src/sim/arrows.rs` | Whom soldiers on walls shoot at, and arrows in the air |
| `src/sim/raid.rs` | Which buildings soldiers burn down |
| `src/sim/combat.rs` | Whom soldiers attack, and what is erased once it has burnt down |
| `src/sim/growth.rs` | How a town spreads by itself |
| `src/sim/front.rs` | The pull of each town's buildings, and the front line between them |
| `src/sim/rival.rs` | The rules the computer paints by |
| `src/sim/attack.rs` | When and where the computer attacks |
| `src/game/ending.rs` | The message when a town has fallen, and starting over |
| `src/sim/order.rs` | What a person can tell a town to do |
| `src/online.rs` | One player's side of a multiplayer game |
| `relay/` | The server for multiplayer games |
| `src/game/` | Window, camera, brush, meshes and toolbar |

`src/sim` does not use the window or renderer, so new rules can be tested in `tests/town.rs`.

Multiplayer relies on every computer working out exactly the same game. In `src/sim`, use the maps from
`maps.rs`, take randomness only from the town's own `Rng`, and stay away from sines, powers and the
like, which differ between systems.
