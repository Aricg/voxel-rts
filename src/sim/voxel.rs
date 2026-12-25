//! The kinds of voxel, what they cost to build and what colour they are.

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[repr(u8)]
pub enum Voxel {
    #[default]
    Air,
    Grass,
    Dirt,
    Sand,
    Rock,
    Water,
    // Resources
    Trunk,
    Branch,
    Leaves,
    Needles,
    Boulder,
    // Paths and yards
    Paving,
    PavingWorn,
    Packed,
    Bridge,
    Fence,
    StackWood,
    StackStone,
    StackFood,
    Hearth,
    Fire,
    // Fields
    Tilled,
    Furrow,
    Sprout,
    WheatGreen,
    WheatRipe,
    GreensYoung,
    Greens,
    PumpkinVine,
    Pumpkin,
    Stubble,
    Straw,
    // Buildings
    Foundation,
    StoneWall,
    Floor,
    Timber,
    Plaster,
    Glass,
    RoofRed,
    RoofBrown,
    RoofSlate,
    RoofThatch,
    RidgeBlue,
    RidgeRed,
    Chimney,
    // Flags
    ClothBlue,
    ClothRed,
    // Town walls
    Rampart,
    /// Part of the doors in a gate. People walk through it, and `game::gates` draws it.
    Door,
    // What a fire leaves behind
    Char,
    // Details
    Well,
    Lantern,
    Bush,
    Barrel,
    FlowerRed,
    FlowerYellow,
    FlowerWhite,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Material {
    Wood,
    Stone,
    Food,
}

/// What a team builds with, so its town can be told apart from far away.
pub struct Livery {
    /// Roofs its homes choose from.
    pub roofs: [Voxel; 4],
    pub ridge: Voxel,
    pub cloth: Voxel,
}

/// One livery per team: blue for the player and red for the rival.
pub const LIVERIES: [Livery; 2] = [
    Livery {
        roofs: [
            Voxel::RoofSlate,
            Voxel::RoofBrown,
            Voxel::RoofSlate,
            Voxel::RoofThatch,
        ],
        ridge: Voxel::RidgeBlue,
        cloth: Voxel::ClothBlue,
    },
    Livery {
        roofs: [
            Voxel::RoofRed,
            Voxel::RoofBrown,
            Voxel::RoofRed,
            Voxel::RoofThatch,
        ],
        ridge: Voxel::RidgeRed,
        cloth: Voxel::ClothRed,
    },
];

impl Voxel {
    pub fn is_air(self) -> bool {
        self == Voxel::Air
    }

    /// Whether the voxel stops a villager. Flowers and crops are walked through.
    pub fn is_solid(self) -> bool {
        !self.is_crop()
            && !matches!(
                self,
                Voxel::Air
                    | Voxel::Door
                    | Voxel::FlowerRed
                    | Voxel::FlowerYellow
                    | Voxel::FlowerWhite
            )
    }

    /// Plants that farmers sow, at any age.
    pub fn is_crop(self) -> bool {
        use Voxel::*;
        matches!(
            self,
            Stubble
                | Sprout
                | WheatGreen
                | WheatRipe
                | GreensYoung
                | Greens
                | PumpkinVine
                | Pumpkin
        )
    }

    /// Things a villager could stand on but should walk around.
    pub fn is_obstacle(self) -> bool {
        use Voxel::*;
        matches!(
            self,
            Water
                | Fence
                | StackWood
                | StackStone
                | StackFood
                | Hearth
                | Fire
                | Well
                | Char
                | Bush
                | Barrel
                | Boulder
                | Straw
        )
    }

    pub fn is_path(self) -> bool {
        matches!(self, Voxel::Paving | Voxel::PavingWorn | Voxel::Bridge)
    }

    pub fn is_stack(self) -> bool {
        matches!(
            self,
            Voxel::StackWood | Voxel::StackStone | Voxel::StackFood
        )
    }

    /// What a builder has to carry to place this. Earthworks, paving and details are free.
    pub fn material(self) -> Option<Material> {
        use Voxel::*;
        match self {
            Floor | Timber | Plaster | RoofRed | RoofBrown | RoofSlate | RoofThatch | RidgeBlue
            | RidgeRed | Fence | Door => Some(Material::Wood),
            Foundation | StoneWall | Chimney | Rampart | Well => Some(Material::Stone),
            _ => None,
        }
    }

    /// How readily the voxel catches fire, from 0 for never to 1.
    pub fn tinder(self) -> f32 {
        use Voxel::*;
        match self {
            RoofThatch | Straw => 0.9,
            WheatRipe => 0.8,
            RoofBrown => 0.6,
            Needles | Branch | Timber | RidgeBlue | RidgeRed | Fence | StackWood | Barrel
            | ClothBlue | ClothRed | Door => 0.5,
            // Stubble does not burn: it is what a fire leaves of a crop.
            WheatGreen => 0.5,
            Trunk | StackFood | Bush | Sprout | GreensYoung | PumpkinVine | Greens | Pumpkin => 0.4,
            Leaves => 0.35,
            Plaster => 0.3,
            // Tiles, slates and windows do not burn, but they come down with what holds them.
            RoofRed | RoofSlate | Glass | Lantern => 0.2,
            _ => 0.0,
        }
    }

    /// Base colour in sRGB.
    pub fn colour(self) -> [u8; 3] {
        use Voxel::*;
        match self {
            Air => [0, 0, 0],
            Grass => [122, 165, 82],
            Dirt => [134, 100, 68],
            Sand => [214, 194, 140],
            Rock => [136, 136, 138],
            Water => [74, 142, 178],
            Trunk | Branch => [104, 76, 52],
            Leaves => [84, 138, 62],
            Needles => [52, 104, 74],
            Boulder => [152, 150, 148],
            Paving => [196, 180, 150],
            PavingWorn => [178, 160, 130],
            Packed => [168, 138, 98],
            Bridge | Door => [160, 118, 74],
            Fence => [146, 106, 66],
            StackWood => [168, 116, 66],
            StackFood => [232, 200, 112],
            Stubble => [196, 168, 96],
            StackStone => [166, 166, 170],
            Hearth => [92, 88, 86],
            Fire => [255, 150, 40],
            Tilled => [104, 72, 50],
            Furrow => [132, 96, 66],
            Sprout => [128, 176, 84],
            WheatGreen => [150, 178, 84],
            WheatRipe => [230, 188, 86],
            GreensYoung => [104, 160, 82],
            Greens => [120, 184, 104],
            PumpkinVine => [84, 134, 62],
            Pumpkin => [230, 126, 44],
            Straw => [222, 190, 110],
            Foundation => [140, 134, 128],
            StoneWall => [172, 166, 156],
            Floor => [172, 130, 84],
            Timber => [98, 68, 46],
            Plaster => [238, 224, 194],
            Glass => [255, 214, 120],
            RoofRed => [184, 82, 58],
            RoofBrown => [142, 92, 60],
            RoofSlate => [88, 104, 128],
            RoofThatch => [204, 164, 84],
            RidgeBlue => [44, 84, 176],
            RidgeRed => [150, 34, 34],
            ClothBlue => [48, 104, 214],
            ClothRed => [212, 44, 40],
            Chimney => [128, 112, 106],
            Rampart => [164, 158, 150],
            Char => [44, 38, 36],
            Well => [146, 146, 150],
            Lantern => [255, 206, 96],
            Bush => [72, 124, 58],
            Barrel => [138, 92, 54],
            FlowerRed => [222, 84, 84],
            FlowerYellow => [246, 208, 80],
            FlowerWhite => [246, 240, 232],
        }
    }

    /// How much the colour varies from voxel to voxel.
    pub fn grain(self) -> f32 {
        use Voxel::*;
        match self {
            Water | Glass | Fire | Lantern => 0.02,
            Plaster => 0.04,
            Grass | Sand => 0.07,
            _ => 0.13,
        }
    }
}
