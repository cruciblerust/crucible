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
            '/interact' => HttpResponse::html('<input name="name" onclick="window.clickedInput = true" onkeydown="window.lastKey = event.key + event.altKey"><select name="choice"><option value="a">Alpha</option><option value="b">Beta</option></select><button data-test="save" onclick="document.querySelector(\'#result\').textContent = document.querySelector(\'input\').value + document.querySelector(\'select\').value">Save</button><p id="result"></p>'),
            '/keyboard' => HttpResponse::html('<input id="key" name="key" onkeydown="window.events = window.events || []; window.events.push([event.key, event.code, event.altKey, event.ctrlKey, event.shiftKey, event.metaKey])"><div id="editable" contenteditable="true"></div>'),
            '/delayed' => HttpResponse::html('<script>setTimeout(() => { const p = document.createElement("p"); p.id = "late"; p.textContent = "ready"; document.body.append(p); }, 120); setTimeout(() => fetch("/data").then((r) => r.text()).then((t) => { window.fetched = t; }), 150)</script>'),
            '/selectors' => HttpResponse::html('<main id="selectors"><div data-test="toolbar"><button data-test="save" onclick="window.saved = (window.saved ?? 0) + 1">Save changes</button><span role="status">ready</span></div><div data-test="panel"><button aria-label="Close dialog" onclick="window.closed = true">x</button></div><label for="email">Email address</label><input id="email" name="email"><div role="heading" aria-level="2">Details</div><input type="checkbox" aria-label="Accept terms"><button disabled>Disabled action</button><div hidden><button>Hidden action</button></div><div data-x="a >> b"><span>trap</span></div></main>'),
            '/selectors-extra' => HttpResponse::html('<main id="extra"><label for="user">Username</label><input id="user" placeholder="Your name"><img alt="Crucible logo" src="data:image/gif;base64,R0lGODlhAQABAAAAACw="><button title="Close panel">X</button><button data-testid="save-button">Save</button><p id="copy">Hello <strong>world</strong></p><div id="host"></div><script>const host = document.querySelector(\'#host\'); const root = host.attachShadow({mode: "open"}); root.innerHTML = `<button data-test="shadow-button" onclick="window.shadowClicked = true">Inside shadow</button><span>shadow text</span>`;</script></main>'),
            '/a11y-good' => HttpResponse::html('<html lang="en"><head><title>Accessible</title><meta name="viewport" content="width=device-width, initial-scale=1"></head><body><main><h1>Accessible page</h1><p>Plain text</p><label for="email">Email</label><input id="email" type="text"><button type="button">Save</button><div role="dialog" aria-label="Details"><p>Details</p></div><img src="data:image/gif;base64,R0lGODlhAQABAAAAACw=" alt="Pixel" width="10" height="10"></main></body></html>'),
            '/a11y-bad' => HttpResponse::html('<html lang="en"><head><title>Audit</title><meta name="viewport" content="width=device-width, initial-scale=1, user-scalable=no"></head><body><main><h1>Audit</h1><h3>Skipped</h3><img src="data:image/gif;base64,R0lGODlhAQABAAAAACw=" width="10" height="10"><button style="width:24px;height:24px"></button><input id="unlabeled" type="text"><div role="dialog">Unnamed dialog</div><div style="color:#cccccc;background:#ffffff">Low contrast</div><div role="bogus">Bad role</div><div aria-labelledby="missing">Missing reference</div><div id="duplicate">One</div><div id="duplicate">Two</div><a href="/here"><button type="button">Nested</button></a><div aria-hidden="true"><button type="button">Hidden focusable</button></div><div tabindex="2">Positive order</div></main></body></html>'),
            '/a11y-focus-good' => HttpResponse::html('<html lang="en"><head><title>Focus</title></head><body><main><h1>Focus</h1><button type="button">Save</button></main></body></html>'),
            '/a11y-focus-bad' => HttpResponse::html('<html lang="en"><head><title>Focus</title></head><body><main><h1>Focus</h1><button type="button" style="outline:none;box-shadow:none">No ring</button></main></body></html>'),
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

fn cdp_project(test: &str) -> PathBuf {
    let root = project(test, true);
    common::write_config(
        &root,
        &serde_json::json!({"php": {"bootstrap":"boot.php", "browser": {"requestHandler":"App\\Handler", "backend":"cdp"}}}),
    );
    root
}

fn run_cdp_document(test: &str, document: &str) -> (String, Option<i32>) {
    let root = cdp_project(test);
    std::fs::remove_file(root.join("tests/Pages.crucible.md")).unwrap();
    std::fs::remove_file(root.join("tests/Other.crucible.md")).unwrap();
    std::fs::write(root.join("tests/Browser.crucible.md"), document).unwrap();
    let output = crucible(&root, &[]);
    let text = said(&output);
    let code = output.status.code();
    std::fs::remove_dir_all(&root).unwrap();
    (text, code)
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
        &serde_json::json!({"php": {"browser": {"requestHandler": "App\\Handler", "recorded": true}}}),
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
    assert_browser_oracle(cdp_project("cdp-oracle"));
}

#[test]
#[ignore = "needs Chrome or Chromium; set CRUCIBLE_CHROME if not on PATH"]
fn native_cdp_interactions_run_in_a_php_document() {
    let (text, code) = run_cdp_document(
        "cdp-actions",
        r##"# Actions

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
"##,
    );
    assert_eq!(Some(0), code, "{text}");
}

#[test]
#[ignore = "needs Chrome or Chromium; set CRUCIBLE_CHROME if not on PATH"]
fn native_cdp_supports_selector_chains_and_roles() {
    let (text, code) = run_cdp_document(
        "cdp-selectors",
        r##"# Selectors

```php
use LucianoPereira\Crucible\Browser\Browsing;

it('supports chains and roles in the native browser', function (): void {
    $page = Browsing::visit('/selectors')
        ->assertPresent('role=button[name="Save changes"]')
        ->assertPresent('role=button[name=/Save/]')
        ->assertPresent('role=button[name*="Save"]')
        ->assertPresent('role=checkbox[name="Accept terms"][checked=false]')
        ->assertPresent('role=heading[level=2][name="Details"]')
        ->assertPresent('role=textbox[name="Email address"]')
        ->assertPresent('role=checkbox[name="Accept terms"]')
        ->assertPresent('role=button[name="Disabled action"][disabled]')
        ->assertPresent('role=button[name="Hidden action"][include-hidden]')
        ->assertNotPresent('role=button[name="Hidden action"]')
        ->assertPresent('@toolbar >> role=button[name="Save changes"]')
        ->assertPresent('@toolbar >> @save')
        ->assertPresent('@toolbar >> Save changes')
        ->assertPresent('@save >> text=Save changes')
        ->assertPresent('@panel >> role=button[name="Close dialog"]')
        ->assertNotPresent('@toolbar >> role=button[name="Close dialog"]')
        ->assertPresent('[data-x="a >> b"] >> span')
        ->click('role=button[name="Save changes"]')
        ->click('@toolbar >> Save changes')
        ->fill('role=textbox[name="Email address"]', 'a@b.test')
        ->waitFor('role=textbox[name="Email address"]');
    expect($page->script('window.saved'))->toBe(2)
        ->and($page->script('document.querySelector("#email").value'))->toBe('a@b.test');
});
```
"##,
    );
    assert_eq!(Some(0), code, "{text}");
}

#[test]
#[ignore = "needs Chrome or Chromium; set CRUCIBLE_CHROME if not on PATH"]
fn native_cdp_supports_more_selector_engines_and_shadow_dom() {
    let (text, code) = run_cdp_document(
        "cdp-selectors-extra",
        r##"# More selectors

```php
use LucianoPereira\Crucible\Browser\Browsing;

it('supports label, placeholder, alt, title, testid, xpath, text and shadow selectors', function (): void {
    $page = Browsing::visit('/selectors-extra')
        ->assertPresent('label=Username')
        ->assertPresent('label="Username"')
        ->assertPresent('placeholder="Your name"')
        ->assertPresent('alt=Crucible')
        ->assertPresent('title=Close panel')
        ->assertPresent('testid=save-button')
        ->assertPresent('xpath=//button[@data-testid="save-button"]')
        ->assertPresent('has-text=Hello')
        ->assertPresent('text-is=Hello world')
        ->assertPresent('text-matches=/^Hello\\s+world$/')
        ->assertPresent('css=#host >> css=button')
        ->assertPresent('css=#host >> text=Inside shadow')
        ->assertPresent('css=#host >> role=button[name="Inside shadow"]')
        ->click('testid=shadow-button');
    expect($page->script('window.shadowClicked'))->toBe(true);
});
```
"##,
    );
    assert_eq!(Some(0), code, "{text}");
}

#[test]
#[ignore = "needs Chrome or Chromium; set CRUCIBLE_CHROME if not on PATH"]
fn native_cdp_accessibility_uses_chrome_ax_tree_and_audits_pages() {
    let (text, code) = run_cdp_document(
        "cdp-a11y",
        r##"# Accessibility

```php
use LucianoPereira\Crucible\Browser\Browsing;

it('reads roles and names from Chrome accessibility tree', function (): void {
    $page = Browsing::visit('/selectors');
    expect($page->ariaSnapshot())
        ->toContain('- main')
        ->toContain('- button "Save changes"')
        ->toContain('- heading "Details" [level=2]');
    $tree = $page->accessibilityTree();
    expect($tree['role'] ?? null)->toBe('rootwebarea');
    $page->assertAccessibleName('role=textbox[name="Email address"]', 'Email address');
});

it('passes an accessible page and checks reflow and media', function (): void {
    $page = Browsing::visit('/a11y-good')
        ->assertAccessible()
        ->assertReflows(320)
        ->assertNoHorizontalOverflow()
        ->emulateMedia(['prefers-reduced-motion' => 'reduce']);
    expect($page->script('matchMedia("(prefers-reduced-motion: reduce)").matches'))->toBe(true);
    $trail = Browsing::visit('/a11y-focus-good')->focusTrail();
    expect(count($trail['trail']))->toBe(1)
        ->and($trail['trail'][0]['name'] ?? null)->toBe('Save')
        ->and($trail['trail'][0]['visibleFocus'] ?? false)->toBe(true);
    Browsing::visit('/a11y-focus-good')->assertFocusVisible();
});

it('reports accessibility violations', function (): void {
    $report = Browsing::visit('/a11y-bad')->auditAccessibility();
    $ids = array_column($report['violations'], 'id');
    foreach (['image-alt', 'button-name', 'label', 'aria-valid-role', 'aria-valid-attr-value', 'heading-order', 'duplicate-id', 'nested-interactive', 'meta-viewport', 'color-contrast', 'aria-hidden-focus', 'positive-tabindex'] as $rule) {
        expect(in_array($rule, $ids, true))->toBe(true);
    }
});
```
"##,
    );
    assert_eq!(Some(0), code, "{text}");
}

#[test]
#[ignore = "needs Chrome or Chromium; set CRUCIBLE_CHROME if not on PATH"]
fn native_cdp_assert_accessible_formats_violations() {
    let (text, code) = run_cdp_document(
        "cdp-a11y-fail",
        r##"# Accessibility failures

```php
use LucianoPereira\Crucible\Browser\Browsing;

it('fails with the rule report', function (): void {
    Browsing::visit('/a11y-bad')->assertAccessible(['rules' => ['button-name']]);
});
```
"##,
    );
    assert!(
        text.contains("Expected the page to have no accessibility violations"),
        "{text}"
    );
    assert!(text.contains("[critical] button-name"), "{text}");
    assert!(text.contains("4.1.2"), "{text}");
    assert_eq!(Some(1), code, "{text}");
}

#[test]
#[ignore = "needs Chrome or Chromium; set CRUCIBLE_CHROME if not on PATH"]
fn native_cdp_assert_focus_visible_reports_missing_indicator() {
    let (text, code) = run_cdp_document(
        "cdp-a11y-focus",
        r##"# Accessibility focus

```php
use LucianoPereira\Crucible\Browser\Browsing;

it('reports a missing focus indicator', function (): void {
    Browsing::visit('/a11y-focus-bad')->assertFocusVisible();
});
```
"##,
    );
    assert!(
        text.contains("Expected every keyboard focus stop to show a visible focus indicator"),
        "{text}"
    );
    assert!(text.contains("No ring"), "{text}");
    assert_eq!(Some(1), code, "{text}");
}

#[test]
#[ignore = "needs Chrome or Chromium; set CRUCIBLE_CHROME if not on PATH"]
fn native_cdp_keyboard_waits_and_readiness() {
    let (text, code) = run_cdp_document(
        "cdp-keyboard-waits",
        r##"# Keyboard and waits

```php
use LucianoPereira\Crucible\Browser\Browsing;

it('presses keys, chords and types with real key events', function (): void {
    $page = Browsing::visit('/keyboard')->click('#key');
    $page->press('KeyA')
        ->press('Shift+KeyB')
        ->press('Control+KeyC')
        ->press('?')
        ->press('ArrowLeft')
        ->press('Home')
        ->press('Delete')
        ->press('Backspace')
        ->press('F1')
        ->press('Space')
        ->press('Enter');
    $events = $page->script('window.events.filter((e) => !["Shift", "Control", "Alt", "Meta"].includes(e[0]))');
    expect($events[0])->toBe(['a', 'KeyA', false, false, false, false])
        ->and($events[1])->toBe(['B', 'KeyB', false, false, true, false])
        ->and($events[2])->toBe(['c', 'KeyC', false, true, false, false])
        ->and($events[3])->toBe(['?', 'Slash', false, false, true, false])
        ->and($events[4])->toBe(['ArrowLeft', 'ArrowLeft', false, false, false, false])
        ->and($events[5])->toBe(['Home', 'Home', false, false, false, false])
        ->and($events[6])->toBe(['Delete', 'Delete', false, false, false, false])
        ->and($events[7])->toBe(['Backspace', 'Backspace', false, false, false, false])
        ->and($events[8])->toBe(['F1', 'F1', false, false, false, false])
        ->and($events[9])->toBe([' ', 'Space', false, false, false, false])
        ->and($events[10])->toBe(['Enter', 'Enter', false, false, false, false]);
    $page->fill('key', '')->typeSlowly('key', 'Hi!', 1);
    expect($page->script('document.querySelector("#key").value'))->toBe('Hi!')
        ->and($page->script('window.events.some((e) => e[0] === "H" && e[1] === "KeyH" && e[4] === true)'))->toBe(true);
    $page->fill('#editable', 'contenteditable text');
    expect($page->script('document.querySelector("#editable").textContent'))->toBe('contenteditable text');
});

it('waits for selectors, scripts, readiness and pauses', function (): void {
    $page = Browsing::visit('/delayed')->waitFor('#late', 'visible', 2000);
    expect($page->script('document.querySelector("#late").textContent'))->toBe('ready');
    $page->waitForScript('document.querySelector("#late").textContent === "ready"', 2000)
        ->waitForReady(3000)
        ->waitFor('#absent', 'detached', 1000)
        ->pause(25)
        ->waitForTimeout(10);
    expect($page->script('window.fetched'))->toBe('nothing');
    $page->script('const b = document.createElement("button"); b.setAttribute("role", "button"); b.setAttribute("aria-label", "Later"); document.body.append(b);');
    $page->assertPresent('role=button[name="Later"]');
    Browsing::visit('/interact')->navigate('/delayed', 'domcontentloaded', 2000)->waitFor('#late', 'visible', 2000);
});
```
"##,
    );
    assert_eq!(Some(0), code, "{text}");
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
