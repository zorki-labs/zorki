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
