//! Trailkeeper's engine: GPX, track statistics and pace, following a route, sunrise and
//! sunset, map tile areas and the offline tile store. Shared by Android and iOS.

pub mod follow;
pub mod geo;
pub mod gpx;
pub mod store;
pub mod sun;
pub mod tiles;
pub mod track;

pub use follow::{learn_pace, Course, Progress};
pub use geo::{BBox, TPt};
pub use gpx::Wpt;
pub use store::{clean_track, Library, Pack, Recording, Route, RouteMeta, Settings};
pub use track::{Shape, Stats};
