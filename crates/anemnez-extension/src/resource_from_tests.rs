use std::collections::BTreeMap;

use prost::Message as _;
use prost_types::field_descriptor_proto::{Label, Type};
use prost_types::{DescriptorProto, FieldDescriptorProto};

use super::{Part, Template, Unfilled, value_admits};

fn repo_request() -> DescriptorProto {
    let field = |name: &str, number: i32, ty: Type, label: Label| FieldDescriptorProto {
        name: Some(name.into()),
        number: Some(number),
        r#type: Some(ty as i32),
        label: Some(label as i32),
        ..Default::default()
    };
    DescriptorProto {
        name: Some("RepoRequest".into()),
        field: vec![
            field("owner", 1, Type::String, Label::Optional),
            field("repo", 2, Type::String, Label::Optional),
            field("depth", 3, Type::Uint32, Label::Optional),
            field("tags", 4, Type::String, Label::Repeated),
        ],
        ..Default::default()
    }
}

/// The request's bytes as a caller sends them.
#[derive(Clone, PartialEq, prost::Message)]
struct RepoRequest {
    #[prost(string, tag = "1")]
    owner: String,
    #[prost(string, tag = "2")]
    repo: String,
    #[prost(uint32, tag = "3")]
    depth: u32,
    #[prost(string, repeated, tag = "4")]
    tags: Vec<String>,
}

fn call(owner: &str, repo: &str) -> Vec<u8> {
    RepoRequest { owner: owner.into(), repo: repo.into(), depth: 7, tags: vec!["t".into()] }.encode_to_vec()
}

fn host() -> BTreeMap<String, String> {
    BTreeMap::from([("host".to_owned(), "github.com".to_owned())])
}

/// a-resource-is-built-from-the-call: the template reads whole, its fields from the call's own bytes and its given
/// from what the product handed serve, so the resource names exactly the repository the handler reads.
#[test]
fn a_resource_is_built_from_the_calls_fields_and_the_products_given() {
    let template = Template::check(&repo_request(), "github:{=host}/{owner}/{repo}").expect("checks");
    assert_eq!(
        template.parts(),
        [
            Part::Text("github:".into()),
            Part::Given("host".into()),
            Part::Text("/".into()),
            Part::Field { name: "owner".into(), number: 1 },
            Part::Text("/".into()),
            Part::Field { name: "repo".into(), number: 2 },
        ]
    );
    assert_eq!(template.fill(&call("anemnez", "iris"), &host()), Ok("github:github.com/anemnez/iris".to_owned()));
    // A field sent twice is read as a decoder keeps it, the last, so the resource is the handler's.
    let mut twice = call("first", "iris");
    twice.extend(RepoRequest { owner: "last".into(), ..Default::default() }.encode_to_vec());
    assert_eq!(template.fill(&twice, &host()), Ok("github:github.com/last/iris".to_owned()));
}

/// a-template-is-refused-at-describe-by-name: each placeholder names what it may, a template names at least one field,
/// and every brace closes; each refusal names the placeholder, never "invalid".
#[test]
fn a_template_naming_what_it_may_not_is_refused_by_name() {
    let refused = |t: &str| Template::check(&repo_request(), t).expect_err(t);
    assert_eq!(refused("github:{missing}"), "`{missing}` is not a top-level field of RepoRequest");
    assert_eq!(refused("github:{depth}"), "`{depth}` of RepoRequest is not a string");
    assert_eq!(refused("github:{tags}"), "`{tags}` of RepoRequest is repeated");
    assert_eq!(refused("github:{owner.name}"), "`{owner.name}` is not a top-level field of RepoRequest");
    assert_eq!(
        refused("github:{=host}"),
        "\"github:{=host}\" names no field of RepoRequest: a constant resource is said in the method's description"
    );
    assert!(refused("github:all").contains("names no field"), "plain text is a constant too");
    assert_eq!(refused("github:{owner"), "an unclosed `{` in \"github:{owner\"");
    assert_eq!(refused("github:{owner{repo}}"), "an unclosed `{` in \"github:{owner{repo}}\"");
    assert_eq!(refused("github:owner}"), "a `}` with no `{` before it, in \"github:owner}\"");
    assert_eq!(refused("github:{}/{repo}"), "an empty `{}` names no field");
    assert_eq!(refused("github:{=Host}/{repo}"), "`{=Host}` is no given's name: lowercase letters, digits and `_`");
    assert_eq!(refused("github:{=}/{repo}"), "`{=}` is no given's name: lowercase letters, digits and `_`");
}

/// a-given-not-handed-is-refused-at-start: serve's start names every `{=name}` the product didn't hand, or handed
/// empty, so no call meets one.
#[test]
fn a_given_the_product_did_not_hand_is_named_at_start() {
    let template = Template::check(&repo_request(), "{=forge}:{=host}/{owner}/{repo}").expect("checks");
    assert_eq!(template.unhanded(&host()), ["forge"]);
    let empty = BTreeMap::from([("forge".to_owned(), String::new()), ("host".to_owned(), "h".to_owned())]);
    assert_eq!(template.unhanded(&empty), ["forge"]);
    assert!(template.unhanded(&BTreeMap::from([("forge".into(), "f".into()), ("host".into(), "h".into())])).is_empty());
    assert_eq!(template.fill(&call("a", "b"), &host()), Err(Unfilled::Given("forge".into())));
}

/// a-value-never-reaches-past-its-place: a field's value that is empty or absent, or that holds a separator, a brace
/// or a control character, refuses the call naming the field, never its value; unreadable bytes refuse it too.
#[test]
fn a_value_that_would_reach_past_its_place_refuses_the_call_by_its_field() {
    let template = Template::check(&repo_request(), "github:{=host}/{owner}/{repo}").expect("checks");
    for bad in ["", "a/b", "a:b", "{x}", "a}", "a{", "a\nb", "a\u{0}b", "a\u{7f}"] {
        assert_eq!(template.fill(&call("anemnez", bad), &host()), Err(Unfilled::Field("repo".into())), "{bad:?}");
        assert!(!value_admits(bad), "{bad:?}");
    }
    assert_eq!(template.fill(&RepoRequest::default().encode_to_vec(), &host()), Err(Unfilled::Field("owner".into())));
    assert!(value_admits("iris-app.v2_x"), "names and dots are a repository's");
    // M's must a-dot-segment-is-unread: `.` or `..` as a whole value, plain or percent-encoded, is a segment a reader
    // that resolves paths takes for another place (github:host/../repo is another owner's), so it is refused too.
    for dots in [".", "..", "%2e", "%2E", "%2e%2e", ".%2E", "%2e."] {
        assert_eq!(template.fill(&call(dots, "repo"), &host()), Err(Unfilled::Field("owner".into())), "{dots:?}");
        assert!(!value_admits(dots), "{dots:?}");
    }
    assert!(value_admits("...") && value_admits(".github") && value_admits("a.."), "dots within a name are a name's");
    // M's must a-percent-is-no-escape: `%` is refused outright, so no value is percent-encoded into a separator or a
    // dot segment that a reader which decodes takes for another place, once or twice encoded.
    for encoded in ["a%2fb", "a%2Fb", "a%3ab", "..%2fother", "a%252fb", "%7bx%7d", "50%"] {
        assert_eq!(
            template.fill(&call("anemnez", encoded), &host()),
            Err(Unfilled::Field("repo".into())),
            "{encoded:?}"
        );
        assert!(!value_admits(encoded), "{encoded:?}");
    }
    // E's should a-resource-is-shown-to-a-person: the resource is the words a card names, so a value holds no character
    // label.rs refuses (a bidi control, an invisible, a line separator, a space other than U+0020, a separator
    // lookalike) and no space at either end. Its 64-character bound isn't a value's: a GitHub name runs to 100.
    for unshown in ["\u{202E}gro", "a\u{200B}b", "a\u{2028}b", " a", "a ", "a\u{00A0}b", "a\u{00B7}b"] {
        assert_eq!(
            template.fill(&call("anemnez", unshown), &host()),
            Err(Unfilled::Field("repo".into())),
            "{unshown:?}"
        );
        assert!(!value_admits(unshown), "{unshown:?}");
    }
    assert!(value_admits(&"r".repeat(100)), "a hundred characters is a GitHub name");
    assert!(value_admits("a b"), "a space within is a name's");
    // A field sent with another wire type, or bytes that aren't a message, read as no message: fail closed.
    assert_eq!(template.fill(&[0x08, 0x01], &host()), Err(Unfilled::Message), "owner as a varint");
    assert_eq!(template.fill(&[0x0a, 0x05, b'a'], &host()), Err(Unfilled::Message), "a short value");
    assert_eq!(template.fill(&[0x0a, 0x02, 0xff, 0xfe], &host()), Err(Unfilled::Message), "not UTF-8");
    assert!(Unfilled::Field("repo".into()).to_string().contains("repo"));
}
