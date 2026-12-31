import copy
import importlib.util
import io
import json
import unittest
import xmlrpc.client
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

SCRIPT = Path(__file__).parents[1] / "scripts" / "check-xmlrpc-url-swap.py"
SPEC = importlib.util.spec_from_file_location("check_xmlrpc_url_swap", SCRIPT)
MODULE = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
SPEC.loader.exec_module(MODULE)

_MISSING = object()


class _Namespace(SimpleNamespace):
    pass


def _to_namespace(tree):
    return _Namespace(
        **{
            key: _to_namespace(value) if isinstance(value, dict) else value
            for key, value in tree.items()
        }
    )


class FakeXmlrpcProxy:
    def __init__(self):
        self.closed = False
        self.calls = []
        self.registered_methods = sorted(
            set(MODULE.DOCUMENTED_METHOD_SIGNATURES) | set(MODULE.SYSTEM_METHODS)
        )
        self.list_methods_override = _MISSING
        self.help_text = "Select pages."
        self.signatures = {
            name: copy.deepcopy(signature)
            for name, signature in MODULE.DOCUMENTED_METHOD_SIGNATURES.items()
        }
        self.signatures["system.multicall"] = [
            {"returnType": "void", "parameters": ["array"]}
        ]
        self.multicall_help_override = None
        self.multicall_signature_override = None
        self.documented_fault_codes = {}
        self.documented_fault_strings = {}
        self.deleted_fault_codes = {}
        self.deleted_fault_strings = {}
        self.unknown_fault_code = -32601
        self.unknown_fault_string = "Unsupported XML-RPC method: not.realMethod"
        self.system = _Namespace(
            listMethods=self._list_methods,
            methodHelp=self._method_help,
            methodSignature=self._method_signature,
            multicall=self._multicall,
        )
        self._install_namespaces()

    def _all_method_names(self):
        yield from MODULE.DOCUMENTED_METHOD_SIGNATURES
        yield from MODULE.DELETED_METHODS
        yield "not.realMethod"

    def _install_namespaces(self):
        tree = {}
        for name in self._all_method_names():
            node = tree
            parts = name.split(".")
            for part in parts[:-1]:
                node = node.setdefault(part, {})
            node[parts[-1]] = self._make_caller(name)
        for key, value in tree.items():
            setattr(self, key, _to_namespace(value))

    def _make_caller(self, full_name):
        def caller(*params):
            return self._call(full_name, *params)

        return caller

    def _call(self, name, *params):
        self.calls.append((name, params))
        if name in MODULE.DOCUMENTED_METHOD_SIGNATURES:
            code = self.documented_fault_codes.get(name, -32602)
            default_string = (
                "Argument posts should be a list of strings or integers"
                if name == "posts.get"
                else ""
            )
            message = self.documented_fault_strings.get(name, default_string)
            raise xmlrpc.client.Fault(code, message)
        if name in MODULE.DELETED_METHODS:
            code = self.deleted_fault_codes.get(name, -32601)
            message = self.deleted_fault_strings.get(
                name, f"Unsupported XML-RPC method: {name}"
            )
            raise xmlrpc.client.Fault(code, message)
        if name == "not.realMethod":
            raise xmlrpc.client.Fault(self.unknown_fault_code, self.unknown_fault_string)
        raise AssertionError(f"unexpected method call: {name}")

    def calls_to(self, name):
        return [params for called, params in self.calls if called == name]

    def _list_methods(self):
        self.calls.append(("system.listMethods", ()))
        if self.list_methods_override is not _MISSING:
            return self.list_methods_override
        return list(self.registered_methods)

    def _method_help(self, name):
        self.calls.append(("system.methodHelp", (name,)))
        return self.help_text

    def _method_signature(self, name):
        self.calls.append(("system.methodSignature", (name,)))
        return self.signatures.get(name)

    def _multicall(self, calls):
        self.calls.append(("system.multicall", (calls,)))
        results = []
        for call in calls:
            name = call["methodName"]
            params = call["params"]
            if name == "system.methodHelp":
                value = (
                    self.multicall_help_override
                    if self.multicall_help_override is not None
                    else self.help_text
                )
            elif name == "system.methodSignature":
                value = (
                    self.multicall_signature_override
                    if self.multicall_signature_override is not None
                    else self.signatures.get(params[0])
                )
            else:
                raise AssertionError(f"unexpected multicall method: {name}")
            results.append([value])
        return results

    def __enter__(self):
        return self

    def __exit__(self, exc_type, exc, tb):
        self.closed = True
        return False

    def close(self):
        self.closed = True


class IsLoopbackHostTest(unittest.TestCase):
    def test_localhost_names_are_loopback(self):
        for host in ("localhost", "LOCALHOST", "LocalHost", "localhost."):
            with self.subTest(host=host):
                self.assertTrue(MODULE.is_loopback_host(host))

    def test_ipv4_loopback_addresses_are_loopback(self):
        for host in ("127.0.0.1", "127.0.0.2", "127.255.255.254"):
            with self.subTest(host=host):
                self.assertTrue(MODULE.is_loopback_host(host))

    def test_ipv6_loopback_address_is_loopback(self):
        self.assertTrue(MODULE.is_loopback_host("::1"))

    def test_non_loopback_hosts_are_rejected(self):
        for host in (
            "example.com",
            "192.0.2.1",
            "10.0.0.1",
            "::2",
            "",
            "localhost.localdomain",
        ):
            with self.subTest(host=host):
                self.assertFalse(MODULE.is_loopback_host(host))


class RequiredEnvironmentTest(unittest.TestCase):
    def test_returns_configured_value(self):
        with mock.patch.dict(MODULE.os.environ, {"NAME": "value"}, clear=True):
            self.assertEqual(MODULE.required_environment("NAME"), "value")

    def test_missing_value_raises(self):
        with mock.patch.dict(MODULE.os.environ, {}, clear=True):
            with self.assertRaisesRegex(
                MODULE.ConformanceError, "Missing required environment value: NAME"
            ):
                MODULE.required_environment("NAME")

    def test_empty_value_raises(self):
        with mock.patch.dict(MODULE.os.environ, {"NAME": ""}, clear=True):
            with self.assertRaisesRegex(
                MODULE.ConformanceError, "Missing required environment value: NAME"
            ):
                MODULE.required_environment("NAME")


class AuthenticatedEndpointTest(unittest.TestCase):
    def test_http_endpoint_with_port_and_query(self):
        result = MODULE.authenticated_endpoint(
            "http://localhost:8080/xml-rpc-api.php?foo=bar#frag", "user", "secret"
        )
        self.assertEqual(
            result, "http://user:secret@localhost:8080/xml-rpc-api.php?foo=bar"
        )

    def test_https_endpoint_without_port(self):
        result = MODULE.authenticated_endpoint(
            "https://127.0.0.1/xml-rpc-api.php", "user", "secret"
        )
        self.assertEqual(result, "https://user:secret@127.0.0.1/xml-rpc-api.php")

    def test_ipv6_loopback_endpoint_is_bracketed(self):
        result = MODULE.authenticated_endpoint(
            "http://[::1]:9000/xml-rpc-api.php", "user", "secret"
        )
        self.assertEqual(result, "http://user:secret@[::1]:9000/xml-rpc-api.php")

    def test_credentials_are_percent_encoded(self):
        result = MODULE.authenticated_endpoint(
            "http://localhost/xml-rpc-api.php", "user name@x", "p:a/ss?word"
        )
        self.assertEqual(
            result,
            "http://user%20name%40x:p%3Aa%2Fss%3Fword@localhost/xml-rpc-api.php",
        )

    def test_localhost_with_trailing_dot_is_allowed(self):
        result = MODULE.authenticated_endpoint(
            "http://localhost./xml-rpc-api.php", "user", "secret"
        )
        self.assertEqual(result, "http://user:secret@localhost./xml-rpc-api.php")

    def test_rejects_non_http_scheme(self):
        with self.assertRaisesRegex(
            MODULE.ConformanceError,
            "XMLRPC_CONFORMANCE_ENDPOINT must be an HTTP\\(S\\) URL",
        ):
            MODULE.authenticated_endpoint(
                "ftp://localhost/xml-rpc-api.php", "user", "secret"
            )

    def test_rejects_missing_scheme_or_hostname(self):
        for endpoint in (
            "localhost/xml-rpc-api.php",
            "http:///xml-rpc-api.php",
            "://localhost/xml-rpc-api.php",
        ):
            with self.subTest(endpoint=endpoint):
                with self.assertRaisesRegex(
                    MODULE.ConformanceError,
                    "XMLRPC_CONFORMANCE_ENDPOINT must be an HTTP\\(S\\) URL",
                ):
                    MODULE.authenticated_endpoint(endpoint, "user", "secret")

    def test_rejects_embedded_userinfo(self):
        for endpoint in (
            "http://other@localhost/xml-rpc-api.php",
            "http://:other@localhost/xml-rpc-api.php",
            "http://other:secret@localhost/xml-rpc-api.php",
        ):
            with self.subTest(endpoint=endpoint):
                with self.assertRaisesRegex(
                    MODULE.ConformanceError,
                    "XMLRPC_CONFORMANCE_ENDPOINT must not contain credentials",
                ):
                    MODULE.authenticated_endpoint(endpoint, "user", "secret")

    def test_rejects_wrong_endpoint_path(self):
        for path in (
            "/",
            "/xml-rpc-api.php/",
            "/XML-RPC-API.PHP",
            "/index.php",
            "",
        ):
            with self.subTest(path=path):
                with self.assertRaisesRegex(
                    MODULE.ConformanceError,
                    "XMLRPC_CONFORMANCE_ENDPOINT must target /xml-rpc-api.php",
                ):
                    MODULE.authenticated_endpoint(
                        f"http://localhost{path}", "user", "secret"
                    )

    def test_rejects_non_loopback_host(self):
        for host in ("example.com", "192.0.2.1", "10.1.2.3", "[::2]"):
            with self.subTest(host=host):
                with self.assertRaisesRegex(
                    MODULE.ConformanceError,
                    "XMLRPC_CONFORMANCE_ENDPOINT must target a loopback host",
                ):
                    MODULE.authenticated_endpoint(
                        f"http://{host}/xml-rpc-api.php", "user", "secret"
                    )


class RemoteMethodTest(unittest.TestCase):
    def test_traverses_nested_namespace_and_passes_params(self):
        received = []

        def select(*params):
            received.append(params)
            return ["result"]

        proxy = _Namespace(pages=_Namespace(select=select))
        method = MODULE.remote_method(proxy, "pages.select")
        self.assertEqual(method({"site": "fixture"}), ["result"])
        self.assertEqual(received, [({"site": "fixture"},)])

    def test_single_segment_method(self):
        proxy = _Namespace(ping=lambda: "pong")
        self.assertEqual(MODULE.remote_method(proxy, "ping")(), "pong")

    def test_missing_attribute_raises_attribute_error(self):
        proxy = _Namespace(pages=_Namespace())
        with self.assertRaises(AttributeError):
            MODULE.remote_method(proxy, "pages.select")


class ExpectFaultTest(unittest.TestCase):
    def test_returns_matching_fault(self):
        fault = xmlrpc.client.Fault(-32601, "Unsupported")

        def method(*params):
            raise fault

        proxy = _Namespace(thing=_Namespace(method=method))
        result = MODULE.expect_fault(proxy, "thing.method", -32601, {"site": "x"})
        self.assertIs(result, fault)
        self.assertEqual(result.faultString, "Unsupported")

    def test_wrong_fault_code_raises_conformance_error(self):
        def method(*params):
            raise xmlrpc.client.Fault(-32602, "wrong")

        proxy = _Namespace(thing=_Namespace(method=method))
        with self.assertRaisesRegex(
            MODULE.ConformanceError, "thing.method returned fault -32602, expected -32601"
        ):
            MODULE.expect_fault(proxy, "thing.method", -32601)

    def test_successful_call_raises_conformance_error(self):
        proxy = _Namespace(thing=_Namespace(method=lambda *params: True))
        with self.assertRaisesRegex(
            MODULE.ConformanceError,
            "thing.method returned successfully, expected fault -32601",
        ):
            MODULE.expect_fault(proxy, "thing.method", -32601)

    def test_non_fault_exception_propagates(self):
        def method(*params):
            raise RuntimeError("transport failure")

        proxy = _Namespace(thing=_Namespace(method=method))
        with self.assertRaisesRegex(RuntimeError, "transport failure"):
            MODULE.expect_fault(proxy, "thing.method", -32601)


class CheckSystemMethodsTest(unittest.TestCase):
    def test_conforming_proxy_passes_and_checks_every_signature(self):
        proxy = FakeXmlrpcProxy()
        MODULE.check_system_methods(proxy, proxy.registered_methods)
        expected_signature_calls = [
            (name,) for name in sorted(MODULE.DOCUMENTED_METHOD_SIGNATURES)
        ] + [("system.multicall",)]
        self.assertEqual(
            proxy.calls_to("system.methodSignature"), expected_signature_calls
        )
        self.assertEqual(proxy.calls_to("system.methodHelp"), [("pages.select",)])
        multicall_params = proxy.calls_to("system.multicall")
        self.assertEqual(len(multicall_params), 1)
        self.assertEqual(
            multicall_params[0][0],
            [
                {"methodName": "system.methodHelp", "params": ("pages.select",)},
                {
                    "methodName": "system.methodSignature",
                    "params": ("pages.select",),
                },
            ],
        )

    def test_missing_system_methods_are_listed_sorted(self):
        proxy = FakeXmlrpcProxy()
        methods = [
            name
            for name in proxy.registered_methods
            if name not in {"system.multicall", "system.methodHelp"}
        ]
        with self.assertRaisesRegex(
            MODULE.ConformanceError,
            "system.listMethods omitted system methods: system.methodHelp, system.multicall",
        ):
            MODULE.check_system_methods(proxy, methods)

    def test_empty_help_text_raises(self):
        proxy = FakeXmlrpcProxy()
        proxy.help_text = ""
        with self.assertRaisesRegex(
            MODULE.ConformanceError,
            "system.methodHelp returned no help for pages.select",
        ):
            MODULE.check_system_methods(proxy, proxy.registered_methods)

    def test_non_string_help_text_raises(self):
        proxy = FakeXmlrpcProxy()
        proxy.help_text = 123
        with self.assertRaisesRegex(
            MODULE.ConformanceError,
            "system.methodHelp returned no help for pages.select",
        ):
            MODULE.check_system_methods(proxy, proxy.registered_methods)

    def test_wrong_documented_signature_raises(self):
        proxy = FakeXmlrpcProxy()
        proxy.signatures["pages.select"] = [["struct", "struct"]]
        with self.assertRaisesRegex(
            MODULE.ConformanceError,
            "pages.select signature is \\[\\['struct', 'struct'\\]\\], "
            "expected \\[\\['array', 'struct'\\]\\]",
        ):
            MODULE.check_system_methods(proxy, proxy.registered_methods)

    def test_missing_documented_signature_raises(self):
        proxy = FakeXmlrpcProxy()
        del proxy.signatures["users.get_me"]
        with self.assertRaisesRegex(
            MODULE.ConformanceError, "users.get_me signature is None"
        ):
            MODULE.check_system_methods(proxy, proxy.registered_methods)

    def test_wrong_multicall_signature_raises(self):
        proxy = FakeXmlrpcProxy()
        proxy.signatures["system.multicall"] = [["array"]]
        with self.assertRaisesRegex(
            MODULE.ConformanceError,
            "system.multicall signature is \\[\\['array'\\]\\]",
        ):
            MODULE.check_system_methods(proxy, proxy.registered_methods)

    def test_multicall_help_mismatch_raises(self):
        proxy = FakeXmlrpcProxy()
        proxy.multicall_help_override = "Different help."
        with self.assertRaisesRegex(
            MODULE.ConformanceError,
            "system.multicall changed system.methodHelp output",
        ):
            MODULE.check_system_methods(proxy, proxy.registered_methods)

    def test_multicall_signature_mismatch_raises(self):
        proxy = FakeXmlrpcProxy()
        proxy.multicall_signature_override = [["struct"]]
        with self.assertRaisesRegex(
            MODULE.ConformanceError,
            "system.multicall changed system.methodSignature output",
        ):
            MODULE.check_system_methods(proxy, proxy.registered_methods)


class CheckDocumentedMethodsTest(unittest.TestCase):
    def test_conforming_proxy_passes_with_expected_params(self):
        proxy = FakeXmlrpcProxy()
        MODULE.check_documented_methods(proxy, proxy.registered_methods)

        documented = sorted(MODULE.DOCUMENTED_METHOD_SIGNATURES)
        expected = []
        for name in documented:
            params = {"unexpected": True} if name == "users.get_me" else {}
            expected.append((name, (params,)))
        expected.append(
            (
                "posts.get",
                ({"site": "url-swap-fixture", "posts": [True]},),
            )
        )
        expected.append(
            (
                "tags.select",
                (
                    {
                        "site": "url-swap-fixture",
                        "pages": [f"page-{index}" for index in range(11)],
                    },
                ),
            )
        )
        self.assertEqual(proxy.calls, expected)

    def test_missing_documented_methods_are_listed_sorted(self):
        proxy = FakeXmlrpcProxy()
        methods = [
            name
            for name in proxy.registered_methods
            if name not in {"tags.select", "categories.select"}
        ]
        with self.assertRaisesRegex(
            MODULE.ConformanceError,
            "system.listMethods omitted documented methods: "
            "categories.select, tags.select",
        ):
            MODULE.check_documented_methods(proxy, methods)

    def test_wrong_fault_code_raises(self):
        proxy = FakeXmlrpcProxy()
        proxy.documented_fault_codes["pages.select"] = -32601
        with self.assertRaisesRegex(
            MODULE.ConformanceError,
            "pages.select returned fault -32601, expected -32602",
        ):
            MODULE.check_documented_methods(proxy, proxy.registered_methods)

    def test_method_returning_successfully_raises(self):
        proxy = FakeXmlrpcProxy()
        original_pages = proxy.pages

        def tracked_select(*params):
            proxy.calls.append(("pages.select", params))
            return []

        proxy.pages = _Namespace(
            get_meta=original_pages.get_meta,
            get_one=original_pages.get_one,
            save_one=original_pages.save_one,
            select=tracked_select,
        )
        with self.assertRaisesRegex(
            MODULE.ConformanceError,
            "pages.select returned successfully, expected fault -32602",
        ):
            MODULE.check_documented_methods(proxy, proxy.registered_methods)

    def test_posts_get_wrong_fault_text_raises(self):
        proxy = FakeXmlrpcProxy()
        proxy.documented_fault_strings["posts.get"] = "Different fault text"
        with self.assertRaisesRegex(
            MODULE.ConformanceError,
            "posts.get returned the wrong fault text for a Boolean post ID",
        ):
            MODULE.check_documented_methods(proxy, proxy.registered_methods)

    def test_tags_select_receives_eleven_pages(self):
        proxy = FakeXmlrpcProxy()
        MODULE.check_documented_methods(proxy, proxy.registered_methods)
        calls = proxy.calls_to("tags.select")
        self.assertEqual(len(calls), 2)
        self.assertEqual(calls[1][0]["pages"], [f"page-{i}" for i in range(11)])


class CheckAbsentMethodsTest(unittest.TestCase):
    def test_conforming_proxy_passes_and_calls_every_deleted_method(self):
        proxy = FakeXmlrpcProxy()
        MODULE.check_absent_methods(proxy, proxy.registered_methods)
        expected = [(name, ({},)) for name in MODULE.DELETED_METHODS]
        expected.append(("not.realMethod", ({},)))
        self.assertEqual(proxy.calls, expected)

    def test_exposed_deleted_methods_are_listed_sorted(self):
        proxy = FakeXmlrpcProxy()
        methods = list(proxy.registered_methods) + ["user.sites", "page.save"]
        with self.assertRaisesRegex(
            MODULE.ConformanceError,
            "system.listMethods exposed deleted methods: page.save, user.sites",
        ):
            MODULE.check_absent_methods(proxy, methods)

    def test_wrong_deleted_method_fault_code_raises(self):
        proxy = FakeXmlrpcProxy()
        proxy.deleted_fault_codes["site.pages"] = -32602
        with self.assertRaisesRegex(
            MODULE.ConformanceError,
            "site.pages returned fault -32602, expected -32601",
        ):
            MODULE.check_absent_methods(proxy, proxy.registered_methods)

    def test_wrong_deleted_method_fault_text_raises(self):
        proxy = FakeXmlrpcProxy()
        proxy.deleted_fault_strings["page.get"] = "Unknown method"
        with self.assertRaisesRegex(
            MODULE.ConformanceError,
            "page.get returned fault text 'Unknown method', expected "
            "'Unsupported XML-RPC method: page.get'",
        ):
            MODULE.check_absent_methods(proxy, proxy.registered_methods)

    def test_wrong_unknown_method_fault_code_or_text_raises(self):
        proxy = FakeXmlrpcProxy()
        proxy.unknown_fault_string = "Unsupported XML-RPC method: other"
        with self.assertRaisesRegex(
            MODULE.ConformanceError,
            "the unknown method returned the wrong fault text",
        ):
            MODULE.check_absent_methods(proxy, proxy.registered_methods)

        proxy = FakeXmlrpcProxy()
        proxy.unknown_fault_code = -32602
        with self.assertRaisesRegex(
            MODULE.ConformanceError,
            "not.realMethod returned fault -32602, expected -32601",
        ):
            MODULE.check_absent_methods(proxy, proxy.registered_methods)


class RunTest(unittest.TestCase):
    def setUp(self):
        self.environment = {
            "XMLRPC_CONFORMANCE_ENDPOINT": (
                "http://localhost:8080/xml-rpc-api.php?foo=bar#frag"
            ),
            "XMLRPC_CONFORMANCE_USERNAME": "user",
            "XMLRPC_CONFORMANCE_PASSWORD": "p@ss",
        }

    def test_success_returns_report_and_closes_proxy(self):
        proxy = FakeXmlrpcProxy()
        with mock.patch.dict(MODULE.os.environ, self.environment, clear=True):
            with mock.patch.object(
                MODULE.xmlrpc.client, "ServerProxy", return_value=proxy
            ) as server_proxy:
                report = MODULE.run()

        server_proxy.assert_called_once_with(
            "http://user:p%40ss@localhost:8080/xml-rpc-api.php?foo=bar",
            allow_none=True,
            use_builtin_types=True,
        )
        self.assertTrue(proxy.closed)
        self.assertEqual(
            report,
            {
                "deleted_methods": list(MODULE.DELETED_METHODS),
                "documented_methods": sorted(MODULE.DOCUMENTED_METHOD_SIGNATURES),
                "endpoint_path": "/xml-rpc-api.php",
                "unknown_method_fault": -32601,
            },
        )
        self.assertEqual(proxy.calls[0], ("system.listMethods", ()))

    def test_missing_environment_values_fail_before_proxy_creation(self):
        for name in self.environment:
            with self.subTest(name=name):
                environment = dict(self.environment)
                del environment[name]
                with mock.patch.dict(MODULE.os.environ, environment, clear=True):
                    with mock.patch.object(
                        MODULE.xmlrpc.client, "ServerProxy"
                    ) as server_proxy:
                        with self.assertRaisesRegex(
                            MODULE.ConformanceError,
                            f"Missing required environment value: {name}",
                        ):
                            MODULE.run()
                        server_proxy.assert_not_called()

    def test_invalid_endpoint_fails_before_proxy_creation(self):
        environment = dict(self.environment)
        environment["XMLRPC_CONFORMANCE_ENDPOINT"] = (
            "http://example.com/xml-rpc-api.php"
        )
        with mock.patch.dict(MODULE.os.environ, environment, clear=True):
            with mock.patch.object(MODULE.xmlrpc.client, "ServerProxy") as server_proxy:
                with self.assertRaisesRegex(
                    MODULE.ConformanceError, "must target a loopback host"
                ):
                    MODULE.run()
                server_proxy.assert_not_called()

    def test_non_list_registered_methods_raise(self):
        proxy = FakeXmlrpcProxy()
        proxy.list_methods_override = "pages.select"
        with mock.patch.dict(MODULE.os.environ, self.environment, clear=True):
            with mock.patch.object(
                MODULE.xmlrpc.client, "ServerProxy", return_value=proxy
            ):
                with self.assertRaisesRegex(
                    MODULE.ConformanceError,
                    "system.listMethods did not return a string array",
                ):
                    MODULE.run()
        self.assertTrue(proxy.closed)

    def test_non_string_registered_methods_raise(self):
        proxy = FakeXmlrpcProxy()
        proxy.list_methods_override = ["pages.select", 1]
        with mock.patch.dict(MODULE.os.environ, self.environment, clear=True):
            with mock.patch.object(
                MODULE.xmlrpc.client, "ServerProxy", return_value=proxy
            ):
                with self.assertRaisesRegex(
                    MODULE.ConformanceError,
                    "system.listMethods did not return a string array",
                ):
                    MODULE.run()

    def test_conformance_failure_propagates_and_closes_proxy(self):
        proxy = FakeXmlrpcProxy()
        proxy.registered_methods.remove("pages.select")
        with mock.patch.dict(MODULE.os.environ, self.environment, clear=True):
            with mock.patch.object(
                MODULE.xmlrpc.client, "ServerProxy", return_value=proxy
            ):
                with self.assertRaisesRegex(
                    MODULE.ConformanceError,
                    "omitted documented methods: pages.select",
                ):
                    MODULE.run()
        self.assertTrue(proxy.closed)


class MainTest(unittest.TestCase):
    def test_success_prints_compact_sorted_json(self):
        report = {
            "unknown_method_fault": -32601,
            "endpoint_path": "/xml-rpc-api.php",
            "documented_methods": ["pages.select"],
            "deleted_methods": ["page.get"],
        }
        stdout = io.StringIO()
        stderr = io.StringIO()
        with mock.patch.object(MODULE, "run", return_value=report):
            with redirect_stdout(stdout), redirect_stderr(stderr):
                status = MODULE.main()
        self.assertEqual(status, 0)
        self.assertEqual(stderr.getvalue(), "")
        self.assertEqual(
            stdout.getvalue(),
            json.dumps(report, sort_keys=True, separators=(",", ":")) + "\n",
        )

    def test_conformance_error_prints_message_and_returns_one(self):
        stdout = io.StringIO()
        stderr = io.StringIO()
        with mock.patch.object(
            MODULE, "run", side_effect=MODULE.ConformanceError("bad response")
        ):
            with redirect_stdout(stdout), redirect_stderr(stderr):
                status = MODULE.main()
        self.assertEqual(status, 1)
        self.assertEqual(stdout.getvalue(), "")
        self.assertEqual(
            stderr.getvalue(), "XML-RPC URL-swap conformance failed: bad response\n"
        )

    def test_unexpected_error_prints_type_name_only_and_returns_one(self):
        stdout = io.StringIO()
        stderr = io.StringIO()
        with mock.patch.object(
            MODULE, "run", side_effect=ValueError("secret detail")
        ):
            with redirect_stdout(stdout), redirect_stderr(stderr):
                status = MODULE.main()
        self.assertEqual(status, 1)
        self.assertEqual(stdout.getvalue(), "")
        self.assertEqual(
            stderr.getvalue(),
            "XML-RPC URL-swap conformance failed unexpectedly: ValueError\n",
        )

    def test_main_runs_end_to_end_against_fake_proxy(self):
        proxy = FakeXmlrpcProxy()
        environment = {
            "XMLRPC_CONFORMANCE_ENDPOINT": "http://127.0.0.1/xml-rpc-api.php",
            "XMLRPC_CONFORMANCE_USERNAME": "user",
            "XMLRPC_CONFORMANCE_PASSWORD": "secret",
        }
        stdout = io.StringIO()
        stderr = io.StringIO()
        with mock.patch.dict(MODULE.os.environ, environment, clear=True):
            with mock.patch.object(
                MODULE.xmlrpc.client, "ServerProxy", return_value=proxy
            ):
                with redirect_stdout(stdout), redirect_stderr(stderr):
                    status = MODULE.main()
        self.assertEqual(status, 0)
        self.assertEqual(stderr.getvalue(), "")
        report = json.loads(stdout.getvalue())
        self.assertEqual(report["endpoint_path"], "/xml-rpc-api.php")
        self.assertEqual(report["unknown_method_fault"], -32601)
        self.assertEqual(
            report["documented_methods"], sorted(MODULE.DOCUMENTED_METHOD_SIGNATURES)
        )
        self.assertEqual(report["deleted_methods"], list(MODULE.DELETED_METHODS))


if __name__ == "__main__":
    unittest.main()
