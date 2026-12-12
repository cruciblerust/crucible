//! `--observe-types` on a project of its own: the source loads with probes in
//! it, and a phpdoc a test's call contradicts fails the run with the value.

use std::path::PathBuf;
use std::process::Command;

mod common;
use common::crucible;

const CART: &str = r#"<?php

declare(strict_types=1);

namespace App;

use App\Contracts\Cast;

final class Cart implements Cast
{
    /** @param list<positive-int> $prices */
    public function total(array $prices): int
    {
        return array_sum($prices);
    }

    /** @return non-empty-string */
    public function label(int $count): string
    {
        return $count === 0 ? '' : "{$count} items";
    }

    /** @param 'shop.cart'|'shop.till' $place a literal with a dot in it */
    public function at(string $place): string
    {
        return " ({$place})";
    }

    /** @param Item $item a name read in this file's namespace */
    public function weigh(Item $item): int
    {
        return $item->grams;
    }

    public function get(mixed $value): mixed
    {
        return $value;
    }

    /** @return \Generator<int, int> */
    public function each(): \Generator
    {
        yield 1;
    }

    /** @return positive-int a call that throws is no claim */
    public function fail(int $n): int
    {
        if ($n > 0) {
            throw new \RuntimeException('no');
        }

        return -1;
    }
}
"#;

const CAST: &str = r#"<?php

declare(strict_types=1);

namespace App\Contracts;

/** @template TGet */
interface Cast
{
    /** @return TGet the class's template, which only PHPStan fills in */
    public function get(mixed $value): mixed;
}
"#;

const ITEM: &str = "<?php\n\ndeclare(strict_types=1);\n\nnamespace App;\n\nfinal class Item\n{\n    public function __construct(public int $grams = 5) {}\n}\n";

const TESTS: &str = r#"# Cart

```php
use App\Cart;
use App\Item;

it('totals', function (): void { expect((new Cart())->total([1, 2]))->toBe(3); });
it('labels none', function (): void { expect((new Cart())->label(0))->toBe(''); });
it('labels some', function (): void { expect((new Cart())->label(2))->toBe('2 items'); });
it('places', function (): void { expect((new Cart())->at('shop.till'))->toBe(' (shop.till)'); });
it('weighs', function (): void { expect((new Cart())->weigh(new Item()))->toBe(5); });
it('gets', function (): void { expect((new Cart())->get(5))->toBe(5); });
it('counts', function (): void { expect(iterator_to_array((new Cart())->each()))->toBe([1]); });
it('fails', function (): void { expect(fn () => (new Cart())->fail(1))->toThrow(RuntimeException::class); });
```
"#;

fn project(test: &str) -> PathBuf {
    let root = common::root("observe", test, &["app/Contracts", "tests"]);
    std::fs::write(root.join("app/Cart.php"), CART).unwrap();
    std::fs::write(root.join("app/Item.php"), ITEM).unwrap();
    std::fs::write(root.join("app/Contracts/Cast.php"), CAST).unwrap();
    std::fs::write(root.join("tests/Cart.crucible.md"), TESTS).unwrap();
    std::fs::write(
        root.join("composer.json"),
        r#"{"autoload": {"psr-4": {"App\\": "app/"}}}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("crucible.md"),
        "# The run\n\n```json\n{\"bootstrap\": \"vendor/autoload.php\", \"source\": [\"app\"]}\n```\n",
    )
    .unwrap();
    let dumped = Command::new("composer")
        .arg("dump-autoload")
        .arg("--quiet")
        .current_dir(&root)
        .status();
    assert!(
        dumped.is_ok_and(|status| status.success()),
        "composer dump-autoload writes the autoloader"
    );
    root
}

#[test]
fn a_phpdoc_a_call_contradicts_fails_the_run_with_the_value() {
    let root = project("contradicted");
    let output = crucible(&root, &["--observe-types"]);
    let written = std::fs::read_to_string(root.join(".crucible.cache/observed-types.json"))
        .unwrap_or_default();
    std::fs::remove_dir_all(&root).unwrap();
    let said = String::from_utf8_lossy(&output.stdout);

    assert!(said.contains("8 tests in 1 files"), "{said}");
    assert!(
        said.contains(": 8 pass"),
        "the probes change no test's outcome: {said}"
    );
    assert!(
        said.contains("app/Cart.php:18 App\\Cart::label() return: @return non-empty-string, $: expected non-empty-string, got \"\" (1 of 2 calls)"),
        "{said}"
    );
    // The dotted literal, the inherited template and the imported name are read
    // as PHPStan reads them; the generator and the call that threw are no claim.
    assert!(
        said.contains("  1 phpdocs contradicted by a test"),
        "{said}"
    );
    assert_eq!(Some(1), output.status.code(), "{said}");

    let written: serde_json::Value = serde_json::from_str(&written).unwrap();
    assert_eq!(1, written["version"]);
    let total = &written["functions"]["App\\Cart::total"];
    assert_eq!("app/Cart.php", total["file"]);
    assert_eq!(1, total["types"]["$prices"]["non-empty-list<positive-int>"]);
    assert_eq!(1, total["types"]["return"]["positive-int"]);
    assert!(
        written["functions"].get("App\\Cart::each").is_none(),
        "a generator is never probed"
    );
}

#[test]
fn a_run_with_no_contradiction_passes() {
    let root = project("held");
    std::fs::write(
        root.join("app/Cart.php"),
        CART.replace("/** @return non-empty-string */", "/** @return string */"),
    )
    .unwrap();
    let output = crucible(&root, &["--observe-types"]);
    std::fs::remove_dir_all(&root).unwrap();
    let said = String::from_utf8_lossy(&output.stdout);

    assert!(
        said.contains("  0 phpdocs contradicted by a test"),
        "{said}"
    );
    assert_eq!(Some(0), output.status.code(), "{said}");
}
