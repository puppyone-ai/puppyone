use super::*;
use core::prelude::v1::test;

const SCHEME: &str = "puppyone-development";

fn link(project: &str, session: Option<&str>) -> Option<ProjectLink> {
    Some(ProjectLink {
        project: project.into(),
        session: session.map(Into::into),
    })
}

#[test]
fn a_project_link_names_its_project_and_conversation() {
    assert_eq!(
        parse(
            "puppyone-development://cloud/projects/4b0e-11ef?session=sess_1",
            SCHEME
        ),
        link("4b0e-11ef", Some("sess_1"))
    );
    assert_eq!(
        parse("puppyone-development://cloud/projects/p1", SCHEME),
        link("p1", None)
    );
}

#[test]
fn a_session_that_is_missing_or_unusable_just_leaves_the_project() {
    for url in [
        "puppyone-development://cloud/projects/p1?session=",
        "puppyone-development://cloud/projects/p1?session=a%2Fb",
        "puppyone-development://cloud/projects/p1?session=..",
        "puppyone-development://cloud/projects/p1?session=a&session=b",
        "puppyone-development://cloud/projects/p1?other=x",
    ] {
        assert_eq!(parse(url, SCHEME), link("p1", None), "{url}");
    }
}

#[test]
fn other_hosts_paths_schemes_and_bad_ids_are_not_project_links() {
    for url in [
        "puppyone-development://templates/projects/p1",
        "puppyone-development://cloud/project/p1",
        "puppyone-development://cloud/projects/",
        "puppyone-development://cloud/projects/p1/extra",
        "puppyone-development://cloud/projects/a_b",
        "puppyone-development://cloud/projects/a%2Fb",
        "puppyone-development://cloud/projects/..",
        "puppyone-development://user@cloud/projects/p1",
        "puppyone-development://cloud:80/projects/p1",
        "puppyone-development://cloud/projects/p1#x",
        "puppyone://cloud/projects/p1",
        "https://cloud/projects/p1",
        "not a url",
    ] {
        assert_eq!(parse(url, SCHEME), None, "{url}");
    }
    let long = format!("puppyone-development://cloud/projects/{}", "a".repeat(101));
    assert_eq!(parse(&long, SCHEME), None);
}

#[test]
fn only_this_schemes_cloud_links_are_claimed() {
    assert!(is_project_link(
        "puppyone-development://cloud/projects/..",
        SCHEME
    ));
    assert!(!is_project_link("puppyone://cloud/projects/p1", SCHEME));
    assert!(!is_project_link(
        "puppyone-development://templates/import",
        SCHEME
    ));
}
