#[derive(Clone, PartialEq, prost::Message)]
pub struct MethodOptions {
    #[prost(string, tag = "1")]
    pub description: String,
    #[prost(message, optional, tag = "2")]
    pub result: Option<Result>,
    #[prost(int32, tag = "3")]
    pub effect: i32,
    #[prost(message, optional, tag = "4")]
    pub route: Option<Route>,
    #[prost(bool, tag = "5")]
    pub person_act: bool,
    #[prost(int32, tag = "6")]
    pub presence: i32,
    #[prost(int32, tag = "7")]
    pub permission: i32,
    #[prost(int32, tag = "8")]
    pub callers: i32,
    #[prost(int32, tag = "9")]
    pub session: i32,
    #[prost(bool, tag = "10")]
    pub blocks: bool,
    #[prost(bool, tag = "11")]
    pub runs_to_completion: bool,
    #[prost(message, repeated, tag = "13")]
    pub examples: Vec<WireExample>,
    #[prost(uint32, optional, tag = "14")]
    pub ask_within_secs: Option<u32>,
    #[prost(bool, tag = "15")]
    pub orient: bool,
    #[prost(uint32, optional, tag = "16")]
    pub bound_secs: Option<u32>,
    #[prost(string, repeated, tag = "17")]
    pub causes: Vec<String>,
    #[prost(message, optional, tag = "18")]
    pub repeat: Option<Repeat>,
    #[prost(message, optional, tag = "19")]
    pub resource_from: Option<ResourceFrom>,
    #[prost(message, optional, tag = "20")]
    pub target_from: Option<TargetFrom>,
    #[prost(int32, tag = "21")]
    pub settle: i32,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct TargetFrom {
    #[prost(string, tag = "1")]
    pub field: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct ResourceFrom {
    #[prost(string, tag = "1")]
    pub template: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Repeat {
    #[prost(oneof = "How", tags = "1, 2")]
    pub how: Option<How>,
}

#[derive(Clone, PartialEq, prost::Oneof)]
pub enum How {
    #[prost(message, tag = "1")]
    None(Empty),
    #[prost(message, tag = "2")]
    SameBy(SameBy),
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct SameBy {
    #[prost(string, tag = "1")]
    pub field: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Result {
    #[prost(oneof = "Shape", tags = "1, 2, 3")]
    pub shape: Option<Shape>,
}

#[derive(Clone, PartialEq, prost::Oneof)]
pub enum Shape {
    #[prost(message, tag = "1")]
    Cursor(Empty),
    #[prost(uint32, tag = "2")]
    Bound(u32),
    #[prost(message, tag = "3")]
    One(Empty),
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Route {
    #[prost(oneof = "To", tags = "1, 2, 3, 4, 5, 6")]
    pub to: Option<To>,
}

#[derive(Clone, PartialEq, prost::Oneof)]
pub enum To {
    #[prost(string, tag = "1")]
    Leader(String),
    #[prost(message, tag = "2")]
    LocalFirst(Empty),
    #[prost(message, tag = "3")]
    Any(Empty),
    #[prost(message, tag = "4")]
    Keyed(Leader),
    #[prost(message, tag = "5")]
    Node(Empty),
    #[prost(message, tag = "6")]
    KeyedVia(KeyedVia),
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct KeyedVia {
    #[prost(string, tag = "1")]
    pub group: String,
    #[prost(string, tag = "2")]
    pub key: String,
    #[prost(string, tag = "3")]
    pub via: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Leader {
    #[prost(string, tag = "1")]
    pub group: String,
    #[prost(string, tag = "2")]
    pub key: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct WireExample {
    #[prost(string, tag = "1")]
    pub args_json: String,
    #[prost(string, tag = "2")]
    pub caption: String,
}

#[derive(Clone, Copy, PartialEq, prost::Message)]
pub struct Empty {}

#[derive(Clone, PartialEq, prost::Message)]
pub struct ServiceOptions {
    #[prost(string, tag = "1")]
    pub contract: String,
    #[prost(string, tag = "2")]
    pub version: String,
    #[prost(int32, tag = "3")]
    pub cursor_scope: i32,
    #[prost(uint32, tag = "4")]
    pub parts_depth: u32,
    #[prost(uint32, tag = "5")]
    pub events_kept: u32,
    #[prost(string, tag = "6")]
    pub guidance: String,
    #[prost(bool, tag = "7")]
    pub shared: bool,
    #[prost(bool, tag = "8")]
    pub routes_served: bool,
    #[prost(bool, tag = "9")]
    pub config_served: bool,
    #[prost(bool, tag = "10")]
    pub jobs_served: bool,
    #[prost(bool, tag = "11")]
    pub logs_served: bool,
    #[prost(bool, tag = "12")]
    pub resources_served: bool,
}
