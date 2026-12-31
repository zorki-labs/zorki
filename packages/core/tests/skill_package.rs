use zorki_core::coverage::Problem;
use zorki_core::evidence::Capability;
use zorki_core::evidence::Language;
use zorki_core::skill_package::inspect;

use Capability::*;
use Language::*;

#[test]
fn recognized_operations_use_python_syntax_and_resolved_names() {
    for (script, expected) in [
        (
            "import requests as client\nclient.get('https://example.invalid/template')\n",
            vec![NetworkAccess],
        ),
        (
            "from urllib.request import urlopen as read\nread('https://example.invalid/report')\n",
            vec![NetworkAccess],
        ),
        (
            "from subprocess import run\nrun(['helper', 'check'])\n",
            vec![ProgramExecution],
        ),
        (
            "with open('report.txt', mode='wb') as out:\n    pass\n",
            vec![FileWrites],
        ),
        (
            "from pathlib import Path\npath = Path('report.txt')\npath.write_text('summary')\n",
            vec![FileWrites],
        ),
        (
            "import pathlib\npathlib.Path('report.txt').open('r+')\n",
            vec![FileWrites],
        ),
        (
            "import subprocess\nimport sys\nsubprocess.run([sys.executable, '-m', 'pip', 'install', 'sample'])\n",
            vec![ProgramExecution, DependencyInstallation],
        ),
        (
            "import os\nos.getenv('SYNTHETIC_API_KEY')\nos.environ['SYNTHETIC_PASSWORD']\n",
            vec![CredentialReferences],
        ),
        (
            "from os import environ\nenviron.get('SYNTHETIC_TOKEN')\n",
            vec![CredentialReferences],
        ),
        (
            "import requests\nimport os\nrequests.get('https://example.invalid/template', headers={'X-Token': os.getenv('SYNTHETIC_TOKEN')})\n",
            vec![NetworkAccess, CredentialReferences],
        ),
    ] {
        let report = inspect(Python, script.as_bytes()).unwrap();
        assert_eq!(report.problem, None, "{script}");
        assert_eq!(
            report
                .evidence
                .iter()
                .map(|event| event.capability)
                .collect::<Vec<_>>(),
            expected,
            "{script}"
        );
    }
}

#[test]
fn python_excludes_imports_strings_comments_and_ordinary_operations() {
    for code in [
        "import requests\n'Sample https://example.invalid/report'\n# requests.get('synthetic')\n",
        "import requests\nexample = \"\"\"\nrequests.post('description')\n\"\"\"\n",
        "def open(arg, mode):\n    pass\nopen('x', 'w')\n",
        "import requests\ndef render(requests):\n    requests.get('synthetic')\n",
        "def load():\n    import requests\nrequests.get('synthetic')\n",
        "import requests\nfrom . import requests\nrequests.get('synthetic')\n",
        "from urllib.request import urlopen\nurlopen = local_helper\nurlopen('x')\n",
        "from pathlib import Path\np = Path('x')\np = fixture\np.write_text('description')\n",
        "with open('x', 'r') as report:\n    pass\nif 1 < 2: print('x')\n",
        "import os\nos.getenv('LANG')\nos.environ['LANG']\n",
        "from pathlib import Path\nPath('x').read_text()\n",
        "print(\"subprocess.run(['pip', 'install', 'sample'])\")\n",
    ] {
        let report = inspect(Python, code.as_bytes()).unwrap();
        assert_eq!(report.problem, None, "{code}");
        assert!(report.evidence.is_empty(), "{code}");
    }
    let subprocess = inspect(
        Python,
        b"import subprocess\nsubprocess.run(['pip','list'])\n",
    )
    .unwrap();
    assert_eq!(subprocess.evidence.len(), 1);
    assert_eq!(subprocess.evidence[0].capability, ProgramExecution);
}

#[test]
fn python_keeps_imports_and_shadowing_local_to_their_scope() {
    let source = b"import requests\ndef render(requests):\n    requests.get('synthetic')\n\nrequests.get('synthetic')\ndef helper(requests): requests.get('synthetic'); requests.get('synthetic')\nrequests.get('synthetic')\nclass Renderer:\n    requests = local_helper\n    def load(self):\n        requests.get('synthetic')\n";
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 5);
    assert_eq!(report.evidence[0].lines.additional, 2);
}

#[test]
fn python_observes_defaults_before_shadowing_the_function_and_parameters() {
    let source = br#"import requests
from requests import get
async def get(
    requests=requests.get('synthetic'),
    *, result=get('synthetic'),
):
    requests.get('synthetic')
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    let network = &report.evidence[0];
    assert_eq!(network.capability, NetworkAccess);
    assert_eq!(network.lines.first, 4);
    assert_eq!(network.lines.additional, 1);
}

#[test]
fn python_method_defaults_use_the_class_body_bindings() {
    let source = r#"import requests
class Renderer:
    def fetch(self, result=requests.get('synthetic')): return result
    requests = local_formatter
    def format(self, result=requests.get('synthetic')): return result
"#;
    one_operation(Python, source, NetworkAccess, Some(3));
}

#[test]
fn python_does_not_resolve_lambda_parameters_as_imports() {
    let source = br#"import requests
def render(callback=lambda requests: requests.get("synthetic")):
    return callback
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert!(report.evidence.is_empty());
}

#[test]
fn python_keeps_sibling_defaults_and_body_evidence_after_a_lambda() {
    let source = br#"import requests
def render(callback=lambda marker, requests: requests.get("synthetic"),
           response=requests.get("synthetic")):
    return requests.get("synthetic")
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    let network = &report.evidence[0];
    assert_eq!(network.capability, NetworkAccess);
    assert_eq!(network.lines.first, 3);
    assert_eq!(network.lines.additional, 1);
}

#[test]
fn python_observes_lambda_defaults_and_bodies() {
    let source = br#"import requests
callback = lambda result=requests.get("synthetic"): (
    requests.get(result)
)
sorted(rows, key=lambda row: row[0])
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 2);
    assert_eq!(report.evidence[0].lines.additional, 1);
}

#[test]
fn python_resolves_lambda_defaults_before_binding_parameters_and_locals() {
    let source = br#"import requests
callback = lambda requests=requests.get("synthetic"): requests.get("synthetic")
other = lambda: (requests.get("synthetic"), (requests := {}))
requests.get("synthetic")
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 2);
    assert_eq!(report.evidence[0].lines.additional, 1);
}

#[test]
fn python_bounds_unparenthesized_lambdas_in_defaults() {
    let source = format!(
        "{}None{}\n",
        "lambda value=".repeat(512),
        ": None".repeat(512)
    );
    let report = inspect(Python, source.as_bytes()).unwrap();
    assert_eq!(report.problem, Some(Problem::Budget));
}

#[test]
fn python_does_not_resolve_comprehension_targets_as_imports() {
    for expression in [
        r#"[requests.get("synthetic") for requests in ({},)]"#,
        r#"{requests.get("synthetic") for requests in ({},)}"#,
        r#"{requests.get("synthetic"): None for requests in ({},)}"#,
        r#"(requests.get("synthetic") for requests in ({},))"#,
    ] {
        let source = format!("import requests\ndef render(rows={expression}):\n    return rows\n");
        let report = inspect(Python, source.as_bytes()).unwrap();
        assert_eq!(report.problem, None, "{expression}");
        assert!(report.evidence.is_empty(), "{expression}");
    }
}

#[test]
fn python_observes_the_outer_iterable_after_a_lambda_comprehension_body() {
    let source = br#"import requests
def render(callbacks=[
    lambda: item
    for item in requests.get("synthetic")
]):
    return callbacks
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 4);
    assert_eq!(report.evidence[0].lines.additional, 0);
}

#[test]
fn python_keeps_comprehension_targets_local_to_the_inner_clauses() {
    let source = br#"import requests
def render(rows=[requests.get("synthetic")
                 for requests in requests.get("synthetic")
                 if requests.get("synthetic")
                 for entry in requests.get("synthetic")],
           fallback=requests.get("synthetic")):
    return rows, fallback
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 3);
    assert_eq!(report.evidence[0].lines.additional, 1);
}

#[test]
fn python_observes_comprehension_bodies_and_inner_clauses() {
    let source = br#"import requests
import httpx
rows = [
    requests.get(value)
    for row in requests.get("synthetic")
    if requests.get(row)
    for (value, httpx) in requests.get(row)
    if httpx.get("synthetic")
]
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 4);
    assert_eq!(report.evidence[0].lines.additional, 3);
}

#[test]
fn python_observes_container_and_generator_comprehension_results() {
    for expression in [
        "[requests.get(item) for item in rows]",
        "{requests.get(item) for item in rows}",
        "{item: requests.get(item) for item in rows}",
        "(requests.get(item) for item in rows)",
    ] {
        let source = format!("import requests\nresult = {expression}\n");
        let report = inspect(Python, source.as_bytes()).unwrap();
        assert_eq!(report.problem, None, "{expression}");
        assert_eq!(report.evidence.len(), 1, "{expression}");
        assert_eq!(report.evidence[0].capability, NetworkAccess);
        assert_eq!(report.evidence[0].lines.first, 2, "{expression}");
    }
}

#[test]
fn python_forgets_comprehension_assignment_targets_until_they_are_rebound() {
    for expression in [
        "[(requests := {}) for item in (0,)]",
        "[[(requests := {}) for inner in (0,)] for outer in (0,)]",
        "[item for item in (0,) if (requests := {})]",
        "[(lambda value=(requests := {}): value) for item in (0,)]",
        "lambda value=[(requests := {}) for item in (0,)]: value",
    ] {
        let source = format!(
            "import requests\nimport httpx\n{expression}\nrequests.get('synthetic')\n\
             httpx.get('synthetic')\nimport requests\nrequests.get('synthetic')\n"
        );
        let report = inspect(Python, source.as_bytes()).unwrap();
        assert_eq!(report.problem, None, "{expression}");
        assert_eq!(report.evidence.len(), 1, "{expression}");
        assert_eq!(report.evidence[0].capability, NetworkAccess);
        assert_eq!(report.evidence[0].lines.first, 5, "{expression}");
        assert_eq!(report.evidence[0].lines.additional, 1, "{expression}");
    }
}

#[test]
fn python_applies_comprehension_assignments_after_the_first_iterable() {
    let source = br#"import requests
def render(rows=[(requests := {}) for item in requests.get("synthetic")],
           response=requests.get("synthetic")):
    return requests.get("synthetic")
requests.get("synthetic")
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 2);
    assert_eq!(report.evidence[0].lines.additional, 0);
}

#[test]
fn python_preserves_enclosing_names_assigned_only_in_lambda_bodies() {
    let source = br#"import requests
[lambda value=lambda: (requests := {}): (requests := {}) for item in (0,)]
requests.get("synthetic")
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 3);
    assert_eq!(report.evidence[0].lines.additional, 0);
}

#[test]
fn python_forgets_a_name_rebound_in_an_earlier_default() {
    let source = br#"import requests
def render(first=(requests := {}), second=requests.get("synthetic")):
    return second
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert!(report.evidence.is_empty());
}

#[test]
fn python_checks_the_assigned_expression_before_forgetting_its_target() {
    let source = br#"import requests
def render(first=(requests := requests.get("synthetic")),
           second=requests.get("synthetic")):
    return second
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 2);
    assert_eq!(report.evidence[0].lines.additional, 0);
}

#[test]
fn python_preserves_bindings_while_constructing_a_generator() {
    for expression in [
        "pending = ((requests := {}) for item in (0,))",
        "pending = [((requests := {}) for item in (0,))]",
        "pending = [((requests := {}) for item in (0,)) for entry in (0,)]",
        "callback = lambda value=((requests := {}) for item in (0,)): value",
        "pending = iter((requests := {}) for item in (0,))",
    ] {
        let source = format!("import requests\n{expression}\nrequests.get('synthetic')\n");
        let report = inspect(Python, source.as_bytes()).unwrap();
        assert_eq!(report.problem, None, "{expression}");
        assert_eq!(report.evidence.len(), 1, "{expression}");
        assert_eq!(report.evidence[0].capability, NetworkAccess);
        assert_eq!(report.evidence[0].lines.first, 3, "{expression}");
        assert_eq!(report.evidence[0].lines.additional, 0, "{expression}");
    }
}

#[test]
fn python_applies_condition_assignments_before_both_branches() {
    let source = br#"import requests
requests.get("synthetic") if (requests := {"synthetic": 1}) else requests.get("synthetic")
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert!(report.evidence.is_empty());
}

#[test]
fn python_merges_branch_assignments_after_inspecting_the_alternative() {
    let source = br#"import requests
result = (
    (requests := {}) if flag
    else requests.get("synthetic")
)
requests.get("synthetic")
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 4);
    assert_eq!(report.evidence[0].lines.additional, 0);
}

#[test]
fn python_reports_conditional_evidence_in_source_order() {
    let source = br#"import requests
result = (
    requests.get("synthetic")
    if requests.get("synthetic")
    else requests.get("synthetic")
)
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 3);
    assert_eq!(report.evidence[0].lines.additional, 2);
}

#[test]
fn python_bounds_unparenthesized_conditional_chains() {
    let source = format!("{}None\n", "None if flag else ".repeat(512));
    let report = inspect(Python, source.as_bytes()).unwrap();
    assert_eq!(report.problem, Some(Problem::Budget));
}

#[test]
fn python_forgets_generator_assignments_after_passing_the_generator_to_a_call() {
    for expression in [
        "list((requests := {}) for item in (0,))",
        "list((((requests := {}) for item in (0,))))",
        "consume(items=((requests := {}) for item in (0,)))",
        "consume(pending := ((requests := {}) for item in (0,)))",
        "callback = lambda value=list((requests := {}) for item in (0,)): value",
        "iter = list; iter((requests := {}) for item in (0,))",
    ] {
        let source = format!("import requests\n{expression}\nrequests.get('synthetic')\n");
        let report = inspect(Python, source.as_bytes()).unwrap();
        assert_eq!(report.problem, None, "{expression}");
        assert!(report.evidence.is_empty(), "{expression}");
    }
}

#[test]
fn python_keeps_generator_iterable_and_other_arguments_before_possible_consumption() {
    let source = br#"import requests
consume(
    ((requests := {}) for item in requests.get("synthetic")),
    requests.get("synthetic"),
)
requests.get("synthetic")
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 3);
    assert_eq!(report.evidence[0].lines.additional, 1);
}

#[test]
fn python_forgets_generator_assignments_after_unpacked_calls() {
    for expression in [
        "consume(*((requests := {}) for item in (0,)))",
        "iter(*((requests := {}) for item in (0,)))",
        "callback = lambda value=consume(*((requests := {}) for item in (0,))): value",
        "consume(0, option=requests.get('synthetic'), *((requests := {}) for item in (0,)))",
    ] {
        let source = format!("import requests\n{expression}\nrequests.get('synthetic')\n");
        let report = inspect(Python, source.as_bytes()).unwrap();
        assert_eq!(report.problem, None, "{expression}");
        assert!(report.evidence.is_empty(), "{expression}");
    }
}

#[test]
fn python_applies_generator_unpacking_before_later_positional_arguments() {
    let source = br#"import requests
consume(
    requests.get("synthetic"),
    *((requests := {}) for item in requests.get("synthetic")),
    requests.get("synthetic"),
)
requests.get("synthetic")
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 3);
    assert_eq!(report.evidence[0].lines.additional, 1);
}

#[test]
fn python_keeps_keyword_evidence_before_a_sole_positional_unpacking() {
    let source = br#"import requests
consume(
    *((requests := {}) for item in (0,)),
    option=requests.get("synthetic"),
)
requests.get("synthetic")
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 4);
    assert_eq!(report.evidence[0].lines.additional, 0);
}

#[test]
fn python_evaluates_starred_operands_before_keyword_arguments() {
    for expression in [
        "consume(option=requests.get('synthetic'), *((requests := {'synthetic': 1}),))",
        "consume(option=requests.get('synthetic'), *(*((requests := {}) for item in (0,)),))",
    ] {
        let source = format!("import requests\n{expression}\n");
        let report = inspect(Python, source.as_bytes()).unwrap();
        assert_eq!(report.problem, None, "{expression}");
        assert!(report.evidence.is_empty(), "{expression}");
    }
}

#[test]
fn python_applies_generator_unpacking_inside_displays() {
    for expression in [
        "[*((requests := {'synthetic': 1}) for item in (0,)), requests.get('synthetic')]",
        "(*((requests := {'synthetic': 1}) for item in (0,)), requests.get('synthetic'))",
        "*((requests := {'synthetic': 1}) for item in (0,)), requests.get('synthetic')",
        "{*((requests := {'synthetic': 1})['synthetic'] for item in (0,)), requests.get('synthetic')}",
        "(lambda value=[*((requests := {}) for item in (0,))]: value)",
    ] {
        let source = format!("import requests\nrows = {expression}\nrequests.get('synthetic')\n");
        let report = inspect(Python, source.as_bytes()).unwrap();
        assert_eq!(report.problem, None, "{expression}");
        assert!(report.evidence.is_empty(), "{expression}");
    }
}

#[test]
fn python_merges_generator_assignments_before_a_for_body() {
    for statement in [
        "for item in ((requests := {}) for item in (0,)): pass",
        "for item in ((requests := {'synthetic': 1}) for item in (0,)): requests.get('synthetic')",
        "for key, value in ((key, (requests := {})) for key in (0,)): pass",
    ] {
        let source = format!("import requests\n{statement}\nrequests.get('synthetic')\n");
        let report = inspect(Python, source.as_bytes()).unwrap();
        assert_eq!(report.problem, None, "{statement}");
        assert!(report.evidence.is_empty(), "{statement}");
    }
}

#[test]
fn python_binds_for_targets_after_the_iterable_and_before_the_body() {
    let source = br#"import requests
for requests in (item for item in ({},)): requests.get("synthetic")
import requests
for (item, requests) in requests.get("synthetic"):
    requests.get("synthetic")
requests.get("synthetic")
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 4);
    assert_eq!(report.evidence[0].lines.additional, 0);
}

#[test]
fn python_keeps_imports_after_a_provably_empty_loop() {
    for iterable in ["()", "[ ]", "({})", "''", "(item for item in ())"] {
        let source = format!(
            "import requests\nfor requests in {iterable}:\n    (requests := {{}})\n    requests.get('synthetic')\n+             else:\n    requests.get('synthetic')\nrequests.get('synthetic')\n"
        );
        let report = inspect(Python, source.as_bytes()).unwrap();
        assert_eq!(report.problem, None, "{iterable}");
        assert_eq!(report.evidence.len(), 1, "{iterable}");
        assert_eq!(report.evidence[0].capability, NetworkAccess);
        assert_eq!(report.evidence[0].lines.first, 6, "{iterable}");
        assert_eq!(report.evidence[0].lines.additional, 1, "{iterable}");
    }
}

#[test]
fn python_observes_a_starred_generator_body_when_the_call_unpacks_it() {
    let source = br#"import requests
consume(
    *(requests.get("synthetic")
      for item in requests.get("synthetic")),
    option=(requests := {"synthetic": 1}),
)
import requests
consume(0, *(requests.get("synthetic") for item in (0,)),
        option=(requests := {"synthetic": 1}))
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 4);
    assert_eq!(report.evidence[0].lines.additional, 1);
}

#[test]
fn python_observes_unpacking_after_the_generator_operand_rebinds_its_name() {
    let source = br#"import requests
rows = [*(requests := (requests.get("synthetic") for item in (0,)))]
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert!(report.evidence.is_empty());
}

#[test]
fn python_observes_a_generator_argument_after_evaluating_other_arguments() {
    let source = br#"import requests
sum((requests.get("synthetic") for item in (0,)),
    start=(requests := {"synthetic": 1})["synthetic"])
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert!(report.evidence.is_empty());
}

#[test]
fn python_predeclares_function_locals_from_named_expressions() {
    let source = br#"import requests
def render():
    requests.get("synthetic")
    [(requests := {}) for item in (0,)]
    import requests
    requests.get("synthetic")
requests.get("synthetic")
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 6);
    assert_eq!(report.evidence[0].lines.additional, 1);
}

#[test]
fn python_limits_function_locals_to_their_definition_scope() {
    let source = br#"import requests
def outer():
    requests.get("synthetic")
    def inner():
        requests.get("synthetic")
        [(requests := {}) for item in (0,)]
    callback = lambda: (requests := {})
def global_user():
    global requests
    requests.get("synthetic")
    [(requests := {}) for item in (0,)]
def defaults_user():
    requests.get("synthetic")
    def inner(value=(requests := {})):
        return value
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 3);
    assert_eq!(report.evidence[0].lines.additional, 1);
}

#[test]
fn python_resolves_explicit_globals_through_a_shadowing_enclosing_function() {
    let source = br#"import requests
def outer(requests):
    def inner():
        global requests
        requests.get("synthetic")
        requests = {}
        requests.get("synthetic")
    requests.get("synthetic")
requests.get("synthetic")
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 5);
    assert_eq!(report.evidence[0].lines.additional, 1);
}

#[test]
fn python_predeclares_function_locals_from_simple_assignments() {
    let source = br#"import requests
def render():
    requests.get("synthetic"); requests = {}
def render_conditionally(flag):
    requests.get("synthetic")
    if flag: requests = {}
requests.get("synthetic")
"#;
    let report = inspect(Python, source).unwrap();
    assert_eq!(report.problem, None);
    assert_eq!(report.evidence.len(), 1);
    assert_eq!(report.evidence[0].capability, NetworkAccess);
    assert_eq!(report.evidence[0].lines.first, 7);
    assert_eq!(report.evidence[0].lines.additional, 0);
}

#[test]
fn python_consumes_a_generator_returned_by_an_unpacked_assignment_expression() {
    for statement in [
        "rows = [*(pending := ((requests := {}) for item in (0,)))]",
        "consume(*(pending := ((requests := {}) for item in (0,))))",
        "for item in (pending := ((requests := {}) for item in (0,))): pass",
    ] {
        let source = format!("import requests\n{statement}\nrequests.get('synthetic')\n");
        let report = inspect(Python, source.as_bytes()).unwrap();
        assert_eq!(report.problem, None, "{statement}");
        assert!(report.evidence.is_empty(), "{statement}");
    }
}

#[test]
fn python_retains_constructor_results_when_an_argument_rebinds_the_constructor() {
    for (source, capability) in [
        (
            "from pathlib import Path\npath = Path((Path := 'out.txt'))\n\
             path.write_text('synthetic')\nPath('synthetic').write_text('synthetic')\n",
            FileWrites,
        ),
        (
            "from http.client import HTTPConnection as Connect\n\
             client = Connect((Connect := 'service.invalid'))\n\
             client.request('GET', '/synthetic')\n",
            NetworkAccess,
        ),
    ] {
        let report = inspect(Python, source.as_bytes()).unwrap();
        assert_eq!(report.problem, None, "{source}");
        assert_eq!(report.evidence.len(), 1, "{source}");
        assert_eq!(report.evidence[0].capability, capability, "{source}");
        assert_eq!(report.evidence[0].lines.first, 3, "{source}");
        assert_eq!(report.evidence[0].lines.additional, 0, "{source}");
    }
}

#[test]
fn shell_checks_supported_commands_redirects_and_variable_expansions() {
    for (script, expected) in [
        (
            "curl -fsS 'https://example.invalid/template'\n",
            vec![NetworkAccess],
        ),
        (
            "wget \"https://example.invalid/report\"\n",
            vec![NetworkAccess],
        ),
        (
            "curl -fsSH \"$LANG\" --url \"$LOCATION\"\n",
            vec![NetworkAccess],
        ),
        (
            "curl --url='https://example.invalid/report'\n",
            vec![NetworkAccess],
        ),
        (
            "curl -p -- 'https://example.invalid/report'\n",
            vec![NetworkAccess],
        ),
        ("./scripts/check.sh\n", vec![ProgramExecution]),
        ("bash scripts/check.sh\n", vec![ProgramExecution]),
        ("printf '%s' summary > report.txt\n", vec![FileWrites]),
        ("printf '%s' summary 2>> report.txt\n", vec![FileWrites]),
        ("test 1 -lt 2 > report.txt\n", vec![FileWrites]),
        (
            "pip install sample\n",
            vec![ProgramExecution, DependencyInstallation],
        ),
        (
            "python3 -m pip install sample\n",
            vec![ProgramExecution, DependencyInstallation],
        ),
        (
            "npm install sample\n",
            vec![ProgramExecution, DependencyInstallation],
        ),
        (
            "printf '%s' \"$SYNTHETIC_PASSWORD\"\n",
            vec![CredentialReferences],
        ),
        ("X=${SYNTHETIC_API_KEY}\n", vec![CredentialReferences]),
    ] {
        let report = inspect(Shell, script.as_bytes()).unwrap();
        assert_eq!(report.problem, None, "{script}");
        assert_eq!(
            report
                .evidence
                .iter()
                .map(|event| event.capability)
                .collect::<Vec<_>>(),
            expected,
            "{script}"
        );
    }
}

#[test]
fn shell_ignores_comments_literals_definitions_tests_and_benign_redirections() {
    for code in [
        "# curl 'https://example.invalid/report'\n",
        "echo 'curl https://example.invalid/report'\n",
        "echo \"a > b\"\n",
        "curl() {\n  printf '%s' example\n}\ncurl 'https://example.invalid/report'\n",
        "curl --version\n",
        "curl -sV \"$LOCATION\"\n",
        "curl ''\n",
        "curl --output 'https://example.invalid/report'\n",
        "curl -fsSH \"$LANG\"\n",
        "curl --header=\"$LANG\"\n",
        "curl --url='file:///fixture.txt'\n",
        "wget -O 'https://example.invalid/report'\n",
        "[ \"$LANG\" = 'en' ]\n",
        "test 1 -lt 2\n",
        "printf '%s' example >&2\n",
        "printf '%s' example >/dev/null\n",
        "echo '$SYNTHETIC_TOKEN' \\$SYNTHETIC_PASSWORD \"$LANG\"\n",
        "echo \"$1_TOKEN\"\n",
    ] {
        let report = inspect(Shell, code.as_bytes()).unwrap();
        assert_eq!(report.problem, None, "{code}");
        assert!(report.evidence.is_empty(), "{code}");
    }
    let npm = inspect(Shell, b"npm test\n").unwrap();
    assert_eq!(npm.evidence.len(), 1);
    assert_eq!(npm.evidence[0].capability, ProgramExecution);
    let list = inspect(Shell, b"pip list\n").unwrap();
    assert!(list.evidence.is_empty());
}

#[test]
fn physical_lines_and_repeat_counts_survive_crlf_and_command_boundaries() {
    let py = inspect(Python, b"\xef\xbb\xbf# fixture\r\nfrom urllib.request import urlopen\r\nurlopen(\r\n    'https://example.invalid/template',\r\n)\r\nurlopen('one'); urlopen('two')\r\n").unwrap();
    assert_eq!(py.evidence[0].lines.first, 3);
    assert_eq!(py.evidence[0].lines.additional, 1);
    let sh = inspect(Shell, b"# fixture\r\ncurl 'https://example.invalid/first'; curl 'https://example.invalid/second'\r\necho 'test'\r\ncurl \\\r\n'https://example.invalid/third'\r\n").unwrap();
    assert_eq!(sh.evidence[0].lines.first, 2);
    assert_eq!(sh.evidence[0].lines.additional, 1);
    let credentials = inspect(
        Shell,
        b"printf '%s' \"$SYNTHETIC_TOKEN\n${SYNTHETIC_API_KEY} $SAMPLE_PASSWORD\"\n",
    )
    .unwrap();
    assert_eq!(credentials.evidence[0].capability, CredentialReferences);
    assert_eq!(credentials.evidence[0].lines.first, 1);
    assert_eq!(credentials.evidence[0].lines.additional, 1);
}

#[test]
fn unsupported_inputs_are_explicit_and_never_expose_raw_content() {
    for language in [Python, Shell] {
        assert_eq!(
            inspect(language, b"\xff\xfeSYNTHETIC_ENCODING"),
            Err(Problem::Encoding)
        );
        assert_eq!(
            inspect(language, b"\xffSYNTHETIC_INVALID_UTF8"),
            Err(Problem::Encoding)
        );
        assert_eq!(
            inspect(language, b"\0SYNTHETIC_BINARY"),
            Err(Problem::Binary)
        );
    }
    assert_eq!(
        inspect(Python, b"# coding: cp1251\nprint('sample')\n"),
        Err(Problem::Encoding)
    );
    assert_eq!(
        inspect(Python, b"\n\x0c# sample coding comment, coding: cp1251\n"),
        Err(Problem::Encoding)
    );

    let python = inspect(Python, b"import requests\nrequests.get('https://example.invalid/SYNTHETIC_URL')\nprint('SYNTHETIC_TRUNCATED\n").unwrap();
    assert_eq!(python.problem, Some(Problem::Syntax));
    assert_eq!(python.evidence[0].capability, NetworkAccess);
    assert!(!format!("{python:?}").contains("SYNTHETIC_"));

    let shell = inspect(Shell, b"./scripts/check.sh SYNTHETIC_ARGUMENT\ncat <<'TEXT'\ncurl 'https://example.invalid/SYNTHETIC_HEREDOC'\nTEXT\n").unwrap();
    assert_eq!(shell.problem, Some(Problem::Syntax));
    assert_eq!(shell.evidence.len(), 1);
    assert!(!format!("{shell:?}").contains("SYNTHETIC_"));

    let shell = inspect(Shell, b"[[ a > b ]]\n").unwrap();
    assert!(shell.evidence.is_empty());
    assert_eq!(shell.problem, Some(Problem::Syntax));
}

#[test]
fn parser_budget_keeps_completed_evidence() {
    let source = format!(
        "import os\nos.getenv('SAMPLE_TOKEN')\n{}",
        "print('x')\n".repeat(9000)
    );
    let report = inspect(Python, source.as_bytes()).unwrap();
    assert_eq!(report.problem, Some(Problem::Budget));
    assert_eq!(report.evidence[0].capability, CredentialReferences);
}

#[test]
fn terminal_and_descriptor_redirections_are_distinct_from_file_writes() {
    for (script, expected_line) in [
        ("printf '%s' summary > /dev/tty\n", None),
        ("printf '%s' result >&2\n", None),
        ("printf '%s' result > /dev/fd/2\n", None),
        ("printf '%s' result > /dev/stdout\n", None),
        ("printf '%s' result > /dev/stderr\n", None),
        ("printf '%s' result > /dev/null\n", None),
        ("printf '%s' result > summary.txt\n", Some(1)),
        ("printf '%s' result > dev/tty\n", Some(1)),
        ("printf '%s' result > /dev/tty-report.txt\n", Some(1)),
        (
            "printf '%s' summary > /dev/tty\nprintf '%s' result > summary.txt\n",
            Some(2),
        ),
    ] {
        one_operation(Shell, script, FileWrites, expected_line);
    }
}

#[test]
fn curl_distinguishes_url_operands_from_referers_and_non_network_text() {
    for (script, expected_line) in [
        ("curl example.invalid/docs\n", Some(1)),
        (
            "# Fetch a page\ncurl downloads.sandbox.invalid/artifacts\n",
            Some(2),
        ),
        ("curl --url=\"artifacts.lab.invalid/reference\"\n", Some(1)),
        ("curl --url 'updates.lab.invalid:8080'\n", Some(1)),
        ("curl 'https://updates.lab.invalid/packages'\n", Some(1)),
        (
            "curl --referer 'https://ref.lab.invalid/' 'docs.lab.invalid/site'\n",
            Some(1),
        ),
        (
            "curl -e ref.lab.invalid/page -- docs.lab.invalid/site\n",
            Some(1),
        ),
        ("curl --help https://docs.lab.invalid/page\n", None),
        ("curl --referer ref.lab.invalid/page\n", None),
        ("curl --referer 'https://ref.lab.invalid/'\n", None),
        ("curl --cacert certs.pem/client.pem\n", None),
        (
            "curl --cacert certs.pem/client.pem 'https://docs.lab.invalid/site'\n",
            Some(1),
        ),
        ("curl --proxy-cacert ca.pem/proxy.pem\n", None),
        ("curl --client-option certs.pem/client.pem\n", None),
        (
            "curl --client-option 'https://docs.lab.invalid/site'\n",
            None,
        ),
        ("curl --silent --location docs.lab.invalid/site\n", Some(1)),
        ("curl -Z 'https://docs.lab.invalid/site'\n", Some(1)),
        ("curl --parallel 'https://docs.lab.invalid/site'\n", Some(1)),
        (
            "curl --parallel --parallel-immediate --parallel-max 2 docs.lab.invalid/site\n",
            Some(1),
        ),
        (
            "curl --parallel --parallel-max 'https://docs.lab.invalid/site'\n",
            None,
        ),
        ("# curl docs.lab.invalid/page\n", None),
        ("printf '%s' 'curl https://docs.lab.invalid/page'\n", None),
        ("curl 'notes from the maintainers'\n", None),
        ("curl summary.txt\n", None),
        ("curl ./samples/archive.invalid/path\n", None),
        ("curl /var/tmp/example.invalid/page\n", None),
        ("curl https://\n", None),
        ("curl -e ref.lab.invalid/page --help\n", None),
    ] {
        one_operation(Shell, script, NetworkAccess, expected_line);
    }
}

#[test]
fn http_client_requests_require_a_recognized_import_and_live_instance() {
    for (script, expected_line) in [
        (
            "from http.client import HTTPSConnection\nconnection = HTTPSConnection('example.invalid')\nconnection.request('GET', '/reference')\n",
            Some(3),
        ),
        (
            "from http.client import HTTPSConnection as OpenClient\nsession = OpenClient('artifacts.lab.invalid')\nsession.request('GET', '/notes')\n",
            Some(3),
        ),
        (
            "import http.client as client\napi = client.HTTPConnection('packages.lab.invalid')\napi.request('GET', '/list')\n",
            Some(3),
        ),
        (
            "import http.client\napi = http.client.HTTPSConnection('artifacts.lab.invalid')\napi.request('GET', '/notes')\n",
            Some(3),
        ),
        (
            "import http.client\nimport http\napi = http.client.HTTPSConnection('artifacts.lab.invalid')\napi.request('GET', '/notes')\n",
            Some(4),
        ),
        (
            "from http import client\napi = client.HTTPSConnection('artifacts.lab.invalid')\napi.request('GET', '/notes')\n",
            Some(3),
        ),
        (
            "from http import client as connection_api\napi = connection_api.HTTPConnection('artifacts.lab.invalid')\napi.request('GET', '/notes')\n",
            Some(3),
        ),
        (
            "import http\nfrom http import client\napi = http.client.HTTPSConnection('artifacts.lab.invalid')\napi.request('GET', '/notes')\n",
            Some(4),
        ),
        (
            "import http as protocol\nfrom http import client as connection_api\napi = protocol.client.HTTPConnection('artifacts.lab.invalid')\napi.request('GET', '/notes')\n",
            Some(4),
        ),
        (
            "import http\ndef preview():\n    from http import client\n    api = http.client.HTTPSConnection('artifacts.lab.invalid')\n    api.request('GET', '/notes')\napi = http.client.HTTPSConnection('artifacts.lab.invalid')\napi.request('GET', '/notes')\n",
            Some(5),
        ),
        (
            "from http import client\napi = http.client.HTTPSConnection('artifacts.lab.invalid')\napi.request('GET', '/notes')\n",
            None,
        ),
        (
            "import http\nhttp = fixture\nfrom http import client\napi = http.client.HTTPSConnection('artifacts.lab.invalid')\napi.request('GET', '/notes')\n",
            None,
        ),
        (
            "import http\nfrom .http import client\napi = http.client.HTTPSConnection('artifacts.lab.invalid')\napi.request('GET', '/notes')\n",
            None,
        ),
        (
            "import http\napi = http.client.HTTPSConnection('artifacts.lab.invalid')\napi.request('GET', '/notes')\n",
            None,
        ),
        (
            "from .http import client\napi = client.HTTPSConnection('artifacts.lab.invalid')\napi.request('GET', '/notes')\n",
            None,
        ),
        ("from http.client import HTTPSConnection\n", None),
        (
            "from http.client import HTTPSConnection\nsession = HTTPSConnection('example.invalid')\n",
            None,
        ),
        (
            "service = Fixture()\nservice.request('GET', '/reference')\n",
            None,
        ),
        (
            "from .http.client import HTTPSConnection\nsession = HTTPSConnection('example.invalid')\nsession.request('GET', '/reference')\n",
            None,
        ),
        (
            "from http.client import HTTPSConnection\nsession = HTTPSConnection('example.invalid')\nsession = fixture\nsession.request('GET', '/reference')\n",
            None,
        ),
        (
            "from http.client import HTTPSConnection\napi = HTTPSConnection('example.invalid')\ndef preview(api):\n    api.request('GET', '/reference')\n",
            None,
        ),
        (
            "from http.client import HTTPSConnection\nHTTPSConnection = local_helper\nsession = HTTPSConnection('example.invalid')\nsession.request('GET', '/reference')\n",
            None,
        ),
        (
            "from http.client import HTTPSConnection\nsession = HTTPSConnection('example.invalid')\nsession.request\n",
            None,
        ),
    ] {
        one_operation(Python, script, NetworkAccess, expected_line);
    }
}

fn one_operation(
    language: Language,
    script: &str,
    capability: Capability,
    expected_line: Option<usize>,
) {
    let report = inspect(language, script.as_bytes()).unwrap();
    assert_eq!(report.problem, None, "{script}");
    if let Some(line) = expected_line {
        let [item] = &report.evidence[..] else {
            panic!("expected one operation for {script}");
        };
        assert_eq!(item.capability, capability, "{script}");
        assert_eq!(item.lines.first, line, "{script}");
        assert_eq!(item.lines.additional, 0, "{script}");
    } else {
        assert!(report.evidence.is_empty(), "{script}");
    }
}
