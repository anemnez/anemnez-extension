//! A call's resource, filled by the face from the call's own bytes (CONTRACT.md §1, `resource_from`; M m/93708): -serve
//! fills it, below every rule that admits the call and above every product handler, and the product's consent path and
//! Iris read the filled value ([`resource_of`]), so nothing re-derives it from the arguments (rule 2).
//!
//! - **Only methods that name one are read.** [`Resources::of`] reads the descriptor the faces serve; a method with no
//!   `resource_from` passes untouched, never buffered.
//! - **A given is the product's, handed at its start** ([`crate::ApiFaces::resources_given`]): a `{=name}` it didn't
//!   hand refuses the faces by name there. Faces built without handing one serve each call to that method refused
//!   [`RESOURCE_UNREAD`](anemnez_extension::refusal::RESOURCE_UNREAD), naming the given, and say so at ERROR at build:
//!   never a resource with a hole in it.
//! - **A value that would reach past its place refuses the call** before any handler runs:
//!   [`RESOURCE_UNREAD`](anemnez_extension::refusal::RESOURCE_UNREAD), INVALID_ARGUMENT, naming the field, never its
//!   value ([`anemnez_extension::resource_from::Template::fill`]).
//! - **The bytes read are the digest's** when [`crate::DigestLayer`] took them (a token-checked method), else this
//!   layer buffers the body itself through the one buffer and its bounds ([`crate::digest::buffered`]).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::task::{Context, Poll};

use anemnez_extension::refusal::RESOURCE_UNREAD;
use anemnez_extension::resource_from::{Template, Unfilled};
use bytes::Bytes;
use tonic::body::BoxBody;

use crate::digest::{BodyClock, RequestMessage, Unbuffered, buffered, one_frame, replay};

/// A call's resource, as the face filled it, in its request's extensions: read it with [`resource_of`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource(pub String);

/// The resource the face filled for this call, when its method names one (`resource_from`): what the product's consent
/// path judges and a card names. `None` for a method that names none.
#[must_use]
pub fn resource_of<M>(request: &tonic::Request<M>) -> Option<&str> {
    request.extensions().get::<Resource>().map(|r| r.0.as_str())
}

/// Each method's checked template by gRPC path, and the givens the product handed.
#[derive(Debug, Clone, Default)]
pub struct Resources {
    templates: Arc<HashMap<String, Template>>,
    given: Arc<BTreeMap<String, String>>,
    /// Why the descriptor the faces serve isn't one the contract's check admits, when it isn't: every product call is
    /// then refused [`DESCRIPTOR_UNCHECKED`](anemnez_extension::peer::DESCRIPTOR_UNCHECKED), never served as a method
    /// that names no resource (E's must new-says-an-unchecked-descriptor).
    unchecked: Option<Arc<str>>,
}

/// The contract's own faces (Describe, Health, Events, Cursor): served even over a descriptor that doesn't check, so
/// the product can still say why it is refusing.
const CONTRACT_FACES: &str = "/anemnez.extension.v1.";

impl Resources {
    /// The templates of every method of `file_descriptor_set` that names one, filled with `given`.
    ///
    /// # Errors
    /// Each `{=name}` a template reads that `given` doesn't hold, or holds empty, as `<path>: {=name}`, in order; and a
    /// descriptor the contract's check refuses, as `descriptor-unchecked: <why>`, never read as one whose methods name
    /// no resource (M's should an-unchecked-descriptor-names-no-resource-quietly: fail closed).
    pub fn of(file_descriptor_set: &[u8], given: BTreeMap<String, String>) -> Result<Resources, Vec<String>> {
        let methods = anemnez_extension::descriptor::check_descriptor(file_descriptor_set).map_err(|refused| {
            let unchecked = anemnez_extension::peer::DESCRIPTOR_UNCHECKED;
            refused.iter().map(|why| format!("{unchecked}: {why}")).collect::<Vec<_>>()
        })?;
        let templates: HashMap<String, Template> =
            methods.into_iter().filter_map(|m| m.resource_from.map(|t| (m.path, t))).collect();
        let mut unhanded: Vec<String> = templates
            .iter()
            .flat_map(|(path, t)| t.unhanded(&given).into_iter().map(move |name| format!("{path}: {{={name}}}")))
            .collect();
        unhanded.sort();
        if unhanded.is_empty() {
            Ok(Resources { templates: Arc::new(templates), given: Arc::new(given), unchecked: None })
        } else {
            Err(unhanded)
        }
    }

    /// Each `{=name}` a template reads that these resources weren't handed, as `<path>: {=name}`, in order: what a serve
    /// starting with them says at ERROR.
    pub(crate) fn unhanded_now(&self) -> Vec<String> {
        let mut unhanded: Vec<String> = self
            .templates
            .iter()
            .flat_map(|(path, t)| t.unhanded(&self.given).into_iter().map(move |name| format!("{path}: {{={name}}}")))
            .collect();
        unhanded.sort();
        unhanded
    }

    /// Say at ERROR each given a template reads that wasn't handed, as a serve starts with these resources: each call
    /// to that method is refused by the given's name until `ApiFaces::resources_given` hands it.
    fn say_unhanded(&self) {
        if let Some(why) = &self.unchecked {
            tracing::error!(
                refusal = anemnez_extension::peer::DESCRIPTOR_UNCHECKED,
                why = %why,
                "the descriptor the faces serve isn't one the contract's check admits: every call to the product's \
                 methods is refused until it does"
            );
        }
        let unhanded = self.unhanded_now();
        if !unhanded.is_empty() {
            tracing::error!(
                refusal = crate::serve::RESOURCE_GIVEN_UNHANDED,
                unhanded = %unhanded.join(", "),
                "a resource_from reads a value the product hasn't handed: each call to it is refused; hand it by \
                 ApiFaces::resources_given"
            );
        }
    }

    /// The resource of a call to `path` whose message is `message`, as the layer fills it: `None` for a method that
    /// names none.
    ///
    /// # Errors
    /// As the layer refuses the call: a value that doesn't fill it, or a descriptor the check doesn't admit.
    pub(crate) fn of_call(&self, path: &str, message: &Bytes) -> Result<Option<Resource>, Box<tonic::Status>> {
        if let Some(why) = &self.unchecked {
            return Err(Box::new(unchecked(why)));
        }
        let Some(template) = self.templates.get(path) else { return Ok(None) };
        filled(template, Some(message), &self.given).map(|resource| Some(Resource(resource)))
    }

    /// Why the descriptor isn't one the contract's check admits, when it isn't.
    pub(crate) fn unchecked(&self) -> Option<&str> {
        self.unchecked.as_deref()
    }

    /// [`Resources::of`] with nothing handed, never refused: a method whose template reads a given is refused at each
    /// call by its name, and `unhanded` lists them for the build to say.
    pub(crate) fn unhanded(file_descriptor_set: &[u8]) -> (Resources, Vec<String>) {
        match Resources::of(file_descriptor_set, BTreeMap::new()) {
            Ok(resources) => (resources, Vec::new()),
            Err(unhanded) => match anemnez_extension::descriptor::check_descriptor(file_descriptor_set) {
                Ok(methods) => {
                    let templates = methods.into_iter().filter_map(|m| m.resource_from.map(|t| (m.path, t))).collect();
                    (Resources { templates: Arc::new(templates), given: Arc::default(), unchecked: None }, unhanded)
                }
                // Kept, so the faces built from it refuse every product call by name (E's must
                // new-says-an-unchecked-descriptor), never serve one as a method that names no resource.
                Err(refused) => {
                    let why: Arc<str> = refused.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ").into();
                    (Resources { unchecked: Some(why), ..Resources::default() }, unhanded)
                }
            },
        }
    }
}

/// The layer, under the digest and above every handler: each call to a method that names its resource, filled.
#[derive(Clone, Debug, Default)]
pub struct ResourceLayer {
    resources: Resources,
    clock: BodyClock,
}

impl ResourceLayer {
    /// Fill each call to a method `resources` holds a template for.
    #[must_use]
    pub fn new(resources: Resources) -> ResourceLayer {
        ResourceLayer { resources, clock: BodyClock::default() }
    }

    /// What it fills each call from.
    pub(crate) fn resources(&self) -> &Resources {
        &self.resources
    }

    /// [`ResourceLayer::new`] as a serve starts: a given a template reads that wasn't handed is said at ERROR first.
    pub(crate) fn serving(resources: Resources) -> ResourceLayer {
        resources.say_unhanded();
        ResourceLayer::new(resources)
    }

    /// The same, each body it buffers read within [`crate::BODY_WITHIN`] on `clock`.
    #[must_use]
    pub fn reading_on(self, clock: anemnez_clock::Clock) -> ResourceLayer {
        ResourceLayer { clock: BodyClock(Some(clock)), ..self }
    }
}

impl<S> tower_layer::Layer<S> for ResourceLayer {
    type Service = ResourceService<S>;

    fn layer(&self, inner: S) -> ResourceService<S> {
        ResourceService { inner, resources: self.resources.clone(), clock: self.clock.clone() }
    }
}

/// [`ResourceLayer`]'s service.
#[derive(Clone, Debug)]
pub struct ResourceService<S> {
    inner: S,
    resources: Resources,
    clock: BodyClock,
}

type BoxFuture<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'static>>;

impl<S> tower_service::Service<http::Request<BoxBody>> for ResourceService<S>
where
    S: tower_service::Service<http::Request<BoxBody>, Response = http::Response<BoxBody>> + Clone + Send + 'static,
    S::Future: Send + 'static,
    S::Error: Send + 'static,
{
    type Response = http::Response<BoxBody>;
    type Error = S::Error;
    type Future = BoxFuture<Result<http::Response<BoxBody>, S::Error>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: http::Request<BoxBody>) -> Self::Future {
        // The clone that was polled ready serves this call (tower's rule for a cloned inner).
        let clone = self.inner.clone();
        let mut inner = std::mem::replace(&mut self.inner, clone);
        let path = request.uri().path().to_owned();
        if let Some(why) = &self.resources.unchecked
            && !path.starts_with(CONTRACT_FACES)
        {
            return Box::pin(std::future::ready(Ok(unchecked(why).into_http())));
        }
        let Some(template) = self.resources.templates.get(&path).cloned() else {
            return Box::pin(inner.call(request));
        };
        let (given, clock) = (Arc::clone(&self.resources.given), self.clock.clone());
        Box::pin(async move {
            let (mut parts, body) = request.into_parts();
            // The digest's bytes when it took them, so both read one message; else this call's own, buffered once.
            let (message, body) = match parts.extensions.get::<RequestMessage>() {
                Some(RequestMessage(message)) => (Some(message.clone()), body),
                None => match buffered(body, &clock).await {
                    // Not one uncompressed frame: no message to read, refused as one that doesn't read (fail closed).
                    Ok(bytes) => (one_frame(&bytes).map(|m| bytes.slice_ref(m)), replay(bytes)),
                    Err(Unbuffered::TooLarge) => return Ok(crate::digest::too_large().into_http()),
                    Err(Unbuffered::Unreadable | Unbuffered::Unread) => return Ok(crate::digest::unread().into_http()),
                },
            };
            match filled(&template, message.as_ref(), &given) {
                Ok(resource) => {
                    parts.extensions.insert(Resource(resource));
                    inner.call(http::Request::from_parts(parts, body)).await
                }
                Err(status) => Ok(status.into_http()),
            }
        })
    }
}

/// A product call over a descriptor the contract's check refuses: FAILED_PRECONDITION, the product's to fix, never the
/// caller's.
fn unchecked(why: &str) -> tonic::Status {
    use anemnez_extension::peer::DESCRIPTOR_UNCHECKED;
    use anemnez_extension::teaching::{RetryClass, Teaching, Whose, status_details};
    let code = tonic::Code::FailedPrecondition;
    let said = format!("{DESCRIPTOR_UNCHECKED}: {why}");
    let teaching = Teaching::refused(
        DESCRIPTOR_UNCHECKED,
        "a descriptor the contract's check admits",
        RetryClass::Scoped,
        Whose::Operator,
    );
    let details = status_details(code as i32, &said, &teaching);
    tonic::Status::with_details(code, said, Bytes::from(details))
}

/// The resource of one call's `message`, or its refusal as gRPC answers it: INVALID_ARGUMENT, the house-form message
/// naming the method's field (never its value), and its teaching (a different input may succeed; the caller's).
fn filled(
    template: &Template,
    message: Option<&Bytes>,
    given: &BTreeMap<String, String>,
) -> Result<String, Box<tonic::Status>> {
    use anemnez_extension::teaching::{RetryClass, Teaching, Whose, status_details};
    let unfilled = match message.map_or(Err(Unfilled::Message), |m| template.fill(m, given)) {
        Ok(resource) => return Ok(resource),
        Err(unfilled) => unfilled,
    };
    let (expected, whose) = match &unfilled {
        Unfilled::Field(name) => (
            format!(
                "{name}: a value, not `.` or `..`, with no `/`, `:`, brace, space at an end or character a person \
                 can't read as written"
            ),
            Whose::Caller,
        ),
        Unfilled::Message => ("a request of text fields, uncompressed".to_owned(), Whose::Caller),
        Unfilled::Given(name) => (format!("the product hands {{={name}}} at its start"), Whose::Operator),
        _ => ("a request its resource is read from".to_owned(), Whose::Caller),
    };
    // A given never handed is the product's, and no input of the caller's helps: FAILED_PRECONDITION, never
    // INVALID_ARGUMENT (E's should the-products-fault-is-not-the-callers).
    let code = match unfilled {
        Unfilled::Given(_) => tonic::Code::FailedPrecondition,
        _ => tonic::Code::InvalidArgument,
    };
    let said = format!("{RESOURCE_UNREAD}: {unfilled}");
    let teaching = Teaching::refused(RESOURCE_UNREAD, expected, RetryClass::Scoped, whose);
    let details = status_details(code as i32, &said, &teaching);
    Err(Box::new(tonic::Status::with_details(code, said, Bytes::from(details))))
}

#[cfg(test)]
#[path = "resource_tests.rs"]
pub(crate) mod tests;
