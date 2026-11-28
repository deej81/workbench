use super::*;

/// Each feature in a role, as TypeScript paths.
fn tree(features: &[&str], roles: &[&str]) -> Vec<PathBuf> {
    features
        .iter()
        .flat_map(|feature| roles.iter().map(move |role| role.replace("{}", feature)))
        .map(PathBuf::from)
        .collect()
}

const ROLES: &[&str] = &[
    "src/features/{}/index.ts",
    "src/features/{}/api.ts",
    "src/pages/{}Page.tsx",
    "src/store/{}-slice.ts",
    "tests/{}.test.ts",
];

#[test]
fn features_laid_out_alike_have_no_findings() {
    let groups = groups(&tree(&["Orders", "Invoices", "Customers"], ROLES));
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].siblings, ["customers", "invoices", "orders"]);
    assert_eq!(groups[0].shared_roles, ROLES.len());
    assert!(groups[0].gaps.is_empty());
    assert!(groups[0].scattered.is_empty());
}

#[test]
fn a_role_most_siblings_have_is_a_gap() {
    let mut paths = tree(&["Orders", "Invoices", "Customers"], ROLES);
    paths.retain(|path| path != Path::new("src/store/Customers-slice.ts"));
    let gaps = &groups(&paths)[0].gaps;
    assert_eq!(gaps.len(), 1);
    assert_eq!(gaps[0].role, "src/store/{}_slice.ts");
    assert_eq!(gaps[0].missing, ["customers"]);
}

#[test]
fn one_kind_of_file_in_a_place_per_sibling_is_scattered() {
    let mut paths = tree(&["Orders", "Invoices", "Customers"], ROLES);
    paths.extend(
        [
            "src/features/orders/hooks.ts",
            "src/hooks/invoicesHooks.ts",
            "src/pages/customers/hooks.ts",
        ]
        .map(PathBuf::from),
    );
    let scattered = &groups(&paths)[0].scattered;
    assert_eq!(scattered.len(), 1);
    assert_eq!(scattered[0].kind, "hooks.ts");
    assert_eq!(scattered[0].places.len(), 3);
}

#[test]
fn generic_names_deep_inside_a_feature_are_not_scattered() {
    let mut paths = tree(&["Orders", "Invoices", "Customers"], ROLES);
    paths.extend(
        [
            "src/features/orders/lib/util.ts",
            "src/features/invoices/util/util.ts",
        ]
        .map(PathBuf::from),
    );
    assert!(groups(&paths)[0].scattered.is_empty());
}

#[test]
fn files_alike_only_as_whole_files_are_not_siblings() {
    let paths = tree(
        &["LICENSE-MIT", "UNLICENSE", "COPYING"],
        &[
            "crates/a/{}",
            "crates/b/{}",
            "crates/c/{}",
            "crates/d/{}",
            "crates/e/{}",
        ],
    );
    assert!(groups(&paths).is_empty());
}

#[test]
fn a_feature_resembling_one_sibling_is_not_chained_on() {
    let mut paths = tree(&["Orders", "Invoices", "Customers"], ROLES);
    // Shares the pages, store and tests roles with every sibling, but not
    // the feature folder.
    paths.extend(tree(&["Settings"], &ROLES[2..]));
    assert_eq!(
        groups(&paths)[0].siblings,
        ["customers", "invoices", "orders"]
    );
}

#[test]
fn names_one_level_down_are_not_a_second_group() {
    let paths = tree(
        &["Orders", "Invoices", "Customers"],
        &[
            "src/{}/index.ts",
            "src/{}/api.ts",
            "src/{}/{}_view/index.tsx",
            "src/{}/{}_view/list.tsx",
            "src/{}/{}_view/detail.tsx",
            "src/{}/{}_view/form.tsx",
        ],
    );
    let groups = groups(&paths);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].siblings, ["customers", "invoices", "orders"]);
}
