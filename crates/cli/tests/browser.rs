//! The browser tier: crucible drives Chromium through the project's own
//! Playwright and serves each page from the test's process, so the page sees
//! what the test set. Playwright is the real package, linked from the
//! `node_modules` of the project `CRUCIBLE_ORACLE` names; without it those
//! tests are ignored by name.
//!
//! Unix only: they run `sh`, `true` or shell scripts, and link the oracle with a symlink.
#![cfg(unix)]

use std::path::PathBuf;

mod common;
use common::{crucible, said, says};

/// The handler: a page at `/`, a script that fetches `/data` once loaded and
/// writes what it got into a new element, `/data` answering what the test
/// set, `/broken` a script that throws, `/fails` a handler that throws.
const HANDLER: &str = r#"<?php

declare(strict_types=1);

namespace App;

use LucianoPereira\Crucible\Browser\Server\HttpRequest;
use LucianoPereira\Crucible\Browser\Server\HttpResponse;
use LucianoPereira\Crucible\Browser\Server\RequestHandler;

final class Handler implements RequestHandler
{
    public static string $said = 'nothing';

    public function handle(HttpRequest $request): HttpResponse
    {
        return match ($request->path()) {
            '/' => HttpResponse::html('<main data-test="page"><h1>Hello</h1></main><script>setTimeout(() => fetch("/data").then((r) => r.text()).then((t) => { const p = document.createElement("p"); p.id = "said"; p.textContent = t; document.body.append(p) }), 50)</script>'),
            '/data' => new HttpResponse(self::$said, 200, 'text/plain'),
            '/broken' => HttpResponse::html('<script>throw new Error("the page broke")</script>'),
            '/rejected' => HttpResponse::html('<script>Promise.reject(new Error("the promise broke"))</script>'),
            '/interact' => HttpResponse::html('<form><label>Your name <input name="name" onclick="window.clickedInput = true" onkeydown="window.lastKey = event.key + event.altKey"></label><select name="choice"><option value="a">Alpha</option><option value="b">Beta</option></select><button type="button" data-test="save" onclick="document.querySelector(\'#result\').textContent = document.querySelector(\'input\').value + document.querySelector(\'select\').value">Save</button></form><p id="result"></p>'),
            '/fails' => throw new \RuntimeException('the handler failed'),
            default => HttpResponse::notFound(),
        };
    }
}
"#;

const PAGES: &str = r##"# Pages

```php
use LucianoPereira\Crucible\Browser\Browsing;

it('serves the page from the test, with what the test set', function (): void {
    App\Handler::$said = 'set by the test';
    $page = Browsing::visit('/')->waitForNetworkIdle()->assertPresent('@page')->assertPresent('#said');

    expect($page->script('document.querySelector("#said").textContent'))->toBe('set by the test')
        ->and($page->url())->toEndWith('/');
});

it('fails on an element the page lacks', function (): void {
    Browsing::visit('/')->assertPresent('@absent');
});

it('reads the errors the page did not catch', function (): void {
    Browsing::visit('/broken')->assertNoJavaScriptErrors();
});

it('reads unhandled promise rejections', function (): void {
    Browsing::visit('/rejected')->assertNoJavaScriptErrors();
});

it('errors with what the handler threw', function (): void {
    Browsing::visit('/fails');
});
```
"##;

/// A second file, run beside the first: its pages have an address of their own.
const OTHER: &str = r##"# Other

```php
use LucianoPereira\Crucible\Browser\Browsing;

it('has a page of its own', function (): void {
    App\Handler::$said = 'the other file';
    $page = Browsing::visit('/')->waitForNetworkIdle();

    expect($page->script('document.querySelector("#said").textContent'))->toBe('the other file');
});
```
"##;

fn project(test: &str, browser: bool) -> PathBuf {
    let root = common::root("browser", test, &["tests", "app"]);
    std::fs::write(root.join("app/Handler.php"), HANDLER).unwrap();
    std::fs::write(root.join("boot.php"), "<?php\n\nspl_autoload_register(static function (string $class): void {\n    if ($class === 'App\\Handler') {\n        require __DIR__ . '/app/Handler.php';\n    }\n});\n").unwrap();
    std::fs::write(root.join("tests/Pages.crucible.md"), PAGES).unwrap();
    std::fs::write(root.join("tests/Other.crucible.md"), OTHER).unwrap();
    let mut config = serde_json::json!({"php": {"bootstrap": "boot.php"}});
    if browser {
        config["php"]["browser"] = serde_json::json!({"requestHandler": "App\\Handler"});
    }
    common::write_config(&root, &config);
    root
}

#[test]
fn a_visit_in_a_run_that_declares_no_browser_errors_and_says_how_to_declare_one() {
    let root = project("undeclared", false);
    let output = crucible(&root, &["--filter", "has a page of its own"]);
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);

    // Undeclared, crucible answers none of Crucible's browser names, and a miss says why.
    assert!(said.contains("Interface \"LucianoPereira\\Crucible\\Browser\\Server\\RequestHandler\" not found; crucible answers it when the root crucible.toml declares a browser, [php.browser] requestHandler = ..."), "{said}");
    assert_eq!(Some(1), output.status.code(), "{said}");
}

#[test]
fn a_browser_declared_as_anything_but_its_handler_refuses_the_run() {
    let root = project("refused", false);
    common::write_config(
        &root,
        &serde_json::json!({"php": {"browser": {"requestHandler": "App\\Handler", "headed": true}}}),
    );
    let output = crucible(&root, &[]);
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);

    assert!(said.contains("crucible.toml declares `php.browser` as {\"requestHandler\": the class that answers a page's requests}"), "{said}");
    assert_eq!(Some(2), output.status.code(), "{said}");
}

#[test]
#[ignore = "needs CRUCIBLE_ORACLE: a project with playwright and its Chromium installed in node_modules"]
fn pages_load_from_the_test_s_own_process_and_their_assertions_hold() {
    let oracle = PathBuf::from(
        std::env::var("CRUCIBLE_ORACLE").expect("CRUCIBLE_ORACLE names the oracle project"),
    );
    let root = project("oracle", true);
    std::os::unix::fs::symlink(oracle.join("node_modules"), root.join("node_modules")).unwrap();
    assert_browser_oracle(root);
}

#[test]
#[ignore = "needs Chrome or Chromium; set CRUCIBLE_CHROME if not on PATH"]
fn native_cdp_pages_have_the_same_oracle_outcomes() {
    let root = project("cdp-oracle", true);
    common::write_config(
        &root,
        &serde_json::json!({"php": {"bootstrap":"boot.php", "browser": {"requestHandler":"App\\Handler", "backend":"cdp"}}}),
    );
    assert_browser_oracle(root);
}

#[test]
#[ignore = "needs Chrome or Chromium; set CRUCIBLE_CHROME if not on PATH"]
fn native_cdp_interactions_run_in_a_php_document() {
    let root = project("cdp-actions", true);
    common::write_config(
        &root,
        &serde_json::json!({"php": {"bootstrap":"boot.php", "browser": {"requestHandler":"App\\Handler", "backend":"cdp"}}}),
    );
    std::fs::write(root.join("tests/Actions.crucible.md"), r##"# Actions

```php
use LucianoPereira\Crucible\Browser\Browsing;
it('uses browser actions', function (): void {
    $page = Browsing::visit('/interact')->fill('name', 'Hello')->select('choice', 'Beta')->click('@save')->waitFor('#result');
    expect($page->script('document.querySelector("#result").textContent'))->toBe('Hellob');
    $page->keys('name', 'Alt+KeyF');
    expect($page->script('window.lastKey'))->toBe('ftrue')
        ->and($page->script('window.clickedInput ?? false'))->toBe(false);
    $page->script('console.debug = () => { throw new Error("page console used"); }');
    $page->assertNoJavaScriptErrors();
    $page->navigate($page->url() . '#section');
    expect($page->url())->toEndWith('#section');
    $page->script('localStorage.setItem("probe", "first")');
    $other = Browsing::visit('/interact');
    expect($other->script('localStorage.getItem("probe")'))->toBe(null);
});
```
"##).unwrap();
    std::fs::write(
        root.join("tests/Roles.crucible.md"),
        r##"# Roles

```php
use LucianoPereira\Crucible\Browser\Browsing;
it('reads roles and chains', function (): void {
    $page = Browsing::visit('/interact')
        ->assertPresent('role=button[name="save"]')
        ->assertPresent('role=combobox')
        ->assertPresent('form >> role=button')
        ->assertPresent('role=textbox[name="Your name"s]')
        ->fill('role=textbox', 'Ada')
        ->click('form >> role=button[name="Save"]')
        ->waitFor('#result');
    expect($page->script('document.querySelector("#result").textContent'))->toBe('Adaa');
    $page->assertNotPresent('role=button[name="Nope"]')->assertNotPresent('role=heading');
});
```
"##,
    )
    .unwrap();
    let output = crucible(&root, &["--filter", "/uses browser actions|reads roles/"]);
    let text = said(&output);
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(Some(0), output.status.code(), "{text}");
}

fn assert_browser_oracle(root: PathBuf) {
    let output = crucible(&root, &["--jobs", "2"]);
    let screenshot =
        root.join("tests/Browser/Screenshots/it_fails_on_an_element_the_page_lacks.png");
    let png = std::fs::read(&screenshot).unwrap_or_default();
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);

    says(
        &said,
        &[
            "browser App\\Handler",
            "6 tests in 2 files",
            ": 2 pass, 3 fail, 1 error",
            "FAIL  tests/Pages.crucible.md::it fails on an element the page lacks\n      Expected the page to hold @absent, and nothing in it matches.\n",
            "      Expected no error from the page's scripts, and it had:\n      the page broke\n",
            "      Expected no error from the page's scripts, and it had:\n      the promise broke\n",
        ],
    );
    // What the handler threw is the test's error, not a page the test reads on.
    assert!(said.contains("ERROR tests/Pages.crucible.md::it errors with what the handler threw\n      RuntimeException: the handler failed"), "{said}");
    // A test that did not pass leaves its last page behind.
    assert!(
        png.starts_with(b"\x89PNG"),
        "no screenshot at {}",
        screenshot.display()
    );
    assert_eq!(Some(1), output.status.code(), "{said}");
}
