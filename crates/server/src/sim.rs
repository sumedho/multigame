//! In-process simulation for fast tests: the real server game logic (movement, weapons,
//! projectiles, vehicles and physics, damage, respawns) with no network and no clock.
//!
//! Every [`Sim::step`] advances exactly one 64 Hz tick, as fast as the CPU allows, so a minute of
//! gameplay takes well under a second. Players are spawned without a client connection and their
//! input is set directly.
//!
//! ```no_run
//! use game_server::sim::Sim;
//! use shared::protocol::PlayerInput;
//! let mut sim = Sim::new();
//! let p = sim.spawn_player(bevy::math::Vec3::new(0.0, 0.0, 40.0));
//! sim.set_input(p, PlayerInput { forward: 1, ..Default::default() });
//! sim.step_secs(1.0);
//! ```
//!
//! Not covered: anything about the network itself (prediction, interpolation, lag compensation
//! delays). Use the end-to-end scripts for that.

use crate::bots::{BotSettings, ScriptedInput};
use crate::events::{EventRecord, GameEvent, EventLog};
use crate::{GamePlugin, player_bundle};
use avian3d::prelude as av;
use bevy::prelude::*;
use bevy::state::app::StatesPlugin;
use bevy::time::TimeUpdateStrategy;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::server::*;
use lightyear::prelude::*;
use shared::conquest::{ControlPoint, MatchState, PointState, Team};
use shared::protocol::*;
use shared::vehicle::{Seat, Seated, Vehicle};

pub struct Sim {
    pub app: App,
    next_peer: u64,
}

impl Default for Sim {
    fn default() -> Self {
        Self::new()
    }
}

impl Sim {
    /// A world with the level and its vehicles, and no players.
    pub fn new() -> Self {
        Self::with_bots(BotSettings::default())
    }

    pub fn with_bots(bots: BotSettings) -> Self {
        Self::with(GamePlugin { bots, ..default() })
    }

    /// With custom settings (bots, tickets...).
    pub fn with(game: GamePlugin) -> Self {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin, TransformPlugin));
        // One app.update() == one tick.
        app.insert_resource(TimeUpdateStrategy::ManualDuration(shared::TICK_DURATION));
        app.add_plugins(ServerPlugins { tick_duration: shared::TICK_DURATION });
        app.add_plugins(shared::SharedPlugin);
        app.add_plugins(game);
        // A server endpoint that never starts listening: message sends go nowhere.
        app.world_mut().spawn((Name::new("SimServer"), Server, Endpoint::default()));
        // app.run() normally does these; plugins (lightyear's especially) finish setting up here.
        app.finish();
        app.cleanup();
        // The first update runs Startup (level colliders, vehicles, bots) and primes the clock.
        app.update();
        Self { app, next_peer: 1 }
    }

    pub fn world(&mut self) -> &mut World {
        self.app.world_mut()
    }

    pub fn step(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.app.update();
        }
    }

    pub fn step_secs(&mut self, secs: f32) {
        self.step((secs * shared::FIXED_TIMESTEP_HZ as f32).round() as u32);
    }

    pub fn tick(&self) -> u32 {
        self.app.world().resource::<LocalTimeline>().tick().0
    }

    /// A player with no connection, on the smaller team; drive it with [`Sim::set_input`].
    pub fn spawn_player(&mut self, pos: Vec3) -> Entity {
        let team = crate::conquest::pick_team(self.world());
        self.spawn_player_on(team, pos)
    }

    pub fn spawn_player_on(&mut self, team: Team, pos: Vec3) -> Entity {
        let peer = PeerId::Netcode(self.next_peer);
        self.next_peer += 1;
        self.world()
            .spawn((player_bundle(peer, pos, team), ActionState::<PlayerInput>::default()))
            .id()
    }

    /// Switch a player's class right now (re-equipping them).
    pub fn set_class(&mut self, player: Entity, class: shared::classes::Class) {
        self.world().entity_mut(player).insert((
            class,
            Weapon::new(class.weapon()),
            Loadout::for_class(class),
            shared::classes::Gadget::for_class(class),
        ));
    }

    /// Set a vehicle's hull points.
    pub fn set_hull(&mut self, vehicle: Entity, hull: u16) {
        self.world().get_mut::<shared::vehicle::VehicleHealth>(vehicle).unwrap().0 = hull;
    }

    pub fn hull(&self, vehicle: Entity) -> u16 {
        self.get::<shared::vehicle::VehicleHealth>(vehicle).0
    }

    pub fn team(&self, player: Entity) -> Team {
        self.get::<Team>(player)
    }

    /// A control point's state, by name ('A'..'E').
    pub fn point(&mut self, name: char) -> PointState {
        let mut q = self.world().query::<(&ControlPoint, &PointState)>();
        q.iter(self.app.world()).find(|(cp, _)| cp.def().name == name).map(|(_, s)| *s).expect("no such point")
    }

    pub fn set_point(&mut self, name: char, owner: Option<Team>) {
        let mut q = self.world().query::<(&ControlPoint, &mut PointState)>();
        let world = self.app.world_mut();
        let (_, mut st) = q.iter_mut(world).find(|(cp, _)| cp.def().name == name).expect("no such point");
        st.owner = owner;
        st.capture = owner.map_or(0.0, Team::sign);
    }

    pub fn match_state(&mut self) -> MatchState {
        let mut q = self.world().query::<&MatchState>();
        *q.single(self.app.world()).expect("no match")
    }

    pub fn match_state_mut(&mut self) -> Mut<'_, MatchState> {
        let mut q = self.app.world_mut().query::<&mut MatchState>();
        q.single_mut(self.app.world_mut()).expect("no match")
    }

    /// Set a player's input. It's held every tick until changed.
    pub fn set_input(&mut self, player: Entity, input: PlayerInput) {
        self.world().entity_mut(player).insert(ScriptedInput { input, ticks: None });
    }

    /// Hold `input` for `ticks` ticks (stepping the simulation), then go idle.
    pub fn hold(&mut self, player: Entity, input: PlayerInput, ticks: u32) {
        self.set_input(player, input);
        self.step(ticks);
        self.set_input(player, PlayerInput { look: self.get::<Look>(player), ..default() });
    }

    /// Press E for one tick (and release it), e.g. to get in or out of a vehicle.
    pub fn interact(&mut self, player: Entity) {
        let look = self.get::<Look>(player);
        self.hold(player, PlayerInput { interact: true, look, ..default() }, 2);
        self.step(1);
    }

    pub fn get<C: Component + Clone>(&self, e: Entity) -> C {
        self.app
            .world()
            .get::<C>(e)
            .unwrap_or_else(|| panic!("{e:?} has no {}", core::any::type_name::<C>()))
            .clone()
    }

    pub fn try_get<C: Component + Clone>(&self, e: Entity) -> Option<C> {
        self.app.world().get::<C>(e).cloned()
    }

    pub fn exists(&self, e: Entity) -> bool {
        self.app.world().get_entity(e).is_ok()
    }

    pub fn pos(&self, player: Entity) -> Vec3 {
        self.get::<Position>(player).0
    }

    pub fn health(&self, player: Entity) -> Health {
        self.get::<Health>(player)
    }

    pub fn seat(&self, player: Entity) -> Option<Seated> {
        self.try_get::<Seated>(player)
    }

    /// Teleport a player (zeroing their velocity).
    pub fn teleport(&mut self, player: Entity, pos: Vec3) {
        let mut e = self.world().entity_mut(player);
        e.get_mut::<Position>().unwrap().0 = pos;
        e.get_mut::<Velocity>().unwrap().0 = Vec3::ZERO;
    }

    /// Point a player's view at a world position.
    pub fn aim_at(&mut self, player: Entity, target: Vec3) -> Look {
        let eye = self.pos(player) + Vec3::Y * shared::movement::EYE_HEIGHT;
        let d = (target - eye).normalize();
        Look { yaw: (-d.x).atan2(-d.z), pitch: d.y.asin() }
    }

    /// All vehicles, in a stable order (by entity).
    pub fn vehicles(&mut self) -> Vec<Entity> {
        let mut q = self.world().query_filtered::<Entity, With<Vehicle>>();
        let mut v: Vec<_> = q.iter(self.app.world()).collect();
        v.sort();
        v
    }

    /// The vehicle of this kind nearest to `near`.
    pub fn vehicle_near(&mut self, kind: shared::vehicle::Vehicle, near: Vec3) -> Entity {
        let mut q = self.world().query::<(Entity, &shared::vehicle::Vehicle, &av::Position)>();
        q.iter(self.app.world())
            .filter(|(_, k, _)| **k == kind)
            .min_by(|a, b| a.2.0.distance(near).total_cmp(&b.2.0.distance(near)))
            .map(|(e, ..)| e)
            .expect("no vehicle of that kind")
    }

    /// Vehicle pose: (position, rotation, linear velocity).
    pub fn vehicle_pose(&self, vehicle: Entity) -> (Vec3, Quat, Vec3) {
        (
            self.get::<av::Position>(vehicle).0,
            self.get::<av::Rotation>(vehicle).0,
            self.get::<av::LinearVelocity>(vehicle).0,
        )
    }

    /// Move a vehicle (stopping it), facing `yaw` (0 = -Z).
    pub fn place_vehicle(&mut self, vehicle: Entity, pos: Vec3, yaw: f32) {
        self.world().entity_mut(vehicle).insert((
            av::Position(pos),
            av::Rotation(Quat::from_rotation_y(yaw)),
            av::LinearVelocity::ZERO,
            av::AngularVelocity::ZERO,
        ));
    }

    /// Put a player straight into a vehicle seat.
    pub fn seat_in(&mut self, player: Entity, vehicle: Entity, seat: Seat) {
        self.world().entity_mut(player).insert(Seated { vehicle, seat });
    }

    /// Every event so far.
    pub fn events(&self) -> Vec<EventRecord> {
        self.app.world().resource::<EventLog>().all().cloned().collect()
    }

    /// Events matching a predicate.
    pub fn events_where(&self, f: impl Fn(&GameEvent) -> bool) -> Vec<GameEvent> {
        self.events().into_iter().map(|r| r.event).filter(|e| f(e)).collect()
    }
}
