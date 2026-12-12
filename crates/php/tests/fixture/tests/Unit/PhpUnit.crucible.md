# The declared PHPUnit names

What crucible's own classes under the PHPUnit names do, run with the `phpunit` names declared.
What the real packages do with them is `crates/php/tests/oracle/tests/Packages.crucible.md`.
`crates/php/tests/runner.rs` holds the outcome each test must end as.

A case with the class hooks and the per-test ones.

```php
declare(strict_types=1);

use PHPUnit\Framework\Assert;
use PHPUnit\Framework\AssertionFailedError;
use PHPUnit\Framework\Constraint\Constraint;
use PHPUnit\Framework\Constraint\LogicalNot;
use PHPUnit\Framework\Exception;
use PHPUnit\Framework\ExpectationFailedException;
use PHPUnit\Framework\TestCase;
use SebastianBergmann\Comparator\ComparisonFailure;
use SebastianBergmann\Exporter\Exporter;

abstract class HookedCase extends TestCase
{
    /** @var list<string> */
    public static array $log = [];

    public static function setUpBeforeClass(): void
    {
        self::$log[] = 'before class';
    }

    protected function setUp(): void
    {
        self::$log[] = 'setUp ' . $this->name();
    }

    protected function tearDown(): void
    {
        self::$log[] = 'tearDown';
    }
}

uses(HookedCase::class);
```

Constraints: one that overrides `matches` and `failureDescription` in public, one in protected
with more to say, one that replaces `evaluate` and hands `fail` a comparison, and one whose
description ends its own sentence.

```php
final class HasRow extends Constraint
{
    /** @param list<int> $rows */
    public function __construct(private array $rows) {}

    public function matches($row): bool
    {
        return in_array($row, $this->rows, true);
    }

    public function failureDescription($row): string
    {
        return "a row {$row} is in the table";
    }

    public function toString($options = 0): string
    {
        return 'is a row';
    }
}

final class IsEven extends Constraint
{
    public function toString(): string
    {
        return 'is even';
    }

    protected function matches(mixed $other): bool
    {
        return $other % 2 === 0;
    }

    protected function additionalFailureDescription(mixed $other): string
    {
        return "{$other} leaves 1";
    }
}

final class Subset extends Constraint
{
    /** @param array<string, int> $subset */
    public function __construct(private array $subset) {}

    public function evaluate($other, string $description = '', bool $returnResult = false): ?bool
    {
        $patched = array_replace_recursive($other, $this->subset);
        $result  = $other == $patched;
        if ($returnResult) {
            return $result;
        }
        if (!$result) {
            $this->fail($other, $description, new ComparisonFailure($patched, $other, '', ''));
        }

        return null;
    }

    public function toString(): string
    {
        return 'has the subset ' . (new Exporter())->export($this->subset);
    }

    protected function failureDescription($other): string
    {
        return 'an array ' . $this->toString();
    }
}

final class Said extends Constraint
{
    public function toString(): string
    {
        return 'is said';
    }

    protected function failureDescription(mixed $other): string
    {
        return 'it was said.';
    }
}
```

The case's lifecycle and name.

```php
it('runs the class hook, then setUp, before the first test', function (): void {
    expect(HookedCase::$log)->toBe(['before class', 'setUp it runs the class hook, then setUp, before the first test']);
});

it('tears down after each test', function (): void {
    expect(array_slice(HookedCase::$log, 2))->toBe(['tearDown', 'setUp it tears down after each test']);
});

it('counts what was asserted another way', function (): void {
    $this->addToAssertionCount(1);
});

it('skips by the PHPUnit name', function (): void {
    $this->markTestSkipped('later');
});
```

Every assertion in the set, holding; each counts one.

```php
it('passes each assertion', function (): void {
    Assert::assertTrue(true);
    Assert::assertFalse(false);
    Assert::assertNotTrue(1);
    Assert::assertNull(null);
    Assert::assertNotNull(0);
    Assert::assertSame(1, 1);
    Assert::assertNotSame(1, '1');
    Assert::assertEquals(['a' => 1, 'b' => 2], ['b' => 2, 'a' => 1]);
    Assert::assertNotEquals(1, 2);
    Assert::assertEqualsIgnoringCase(['Text/CSV'], ['text/csv']);
    Assert::assertEqualsCanonicalizing([3, 1, 2], [1, 2, 3]);
    Assert::assertCount(2, [1, 2]);
    Assert::assertSameSize([1], [2]);
    Assert::assertEmpty([]);
    Assert::assertNotEmpty('x');
    Assert::assertInstanceOf(stdClass::class, new stdClass());
    Assert::assertIsArray([]);
    Assert::assertArrayHasKey('a', ['a' => null]);
    Assert::assertContains(1, [1]);
    Assert::assertNotContains('1', [1]);
    Assert::assertStringContainsString('ell', 'hello');
    Assert::assertStringNotContainsString('x', 'hello');
    Assert::assertGreaterThanOrEqual(1, 1);
    $this->assertLessThanOrEqual(2, 1);

    expect(Assert::getCount())->toBe(24);
});

it('fails an assertion with its message first', function (): void {
    $this->assertSame(1, 2, 'the counts');
});

it('fails by fail', function (): void {
    Assert::fail('stop');
});

it('throws its failures as the PHPUnit names', function (): void {
    try {
        Assert::assertTrue(false);
    } catch (AssertionFailedError $e) {
        expect($e)->toBeInstanceOf(ExpectationFailedException::class)
            ->toBeInstanceOf(Exception::class)
            ->toBeInstanceOf(RuntimeException::class);
    }
});

it('says an expectation\'s message first', function (): void {
    expect(1, 'the one')->toBe(2);
});
```

Constraints judged, turned around, and failing.

```php
it('judges a constraint by its public matches', function (): void {
    Assert::assertThat(1, new HasRow([1, 2]));
});

it('turns a constraint around', function (): void {
    Assert::assertThat(3, new LogicalNot(new HasRow([1, 2])));
});

it('fails a constraint with its description and what it adds', function (): void {
    Assert::assertThat(3, new IsEven(), 'odd');
});

it('fails a turned constraint with the one it turned', function (): void {
    Assert::assertThat(1, new LogicalNot(new HasRow([1])));
});

it('keeps the comparison a replaced evaluate hands to fail', function (): void {
    try {
        Assert::assertThat(['a' => 1], new Subset(['a' => 2]));
    } catch (ExpectationFailedException $e) {
        expect($e->getComparisonFailure())->toBeInstanceOf(ComparisonFailure::class);
    }
});

it('holds a replaced evaluate', function (): void {
    Assert::assertThat(['a' => 1, 'b' => 2], new Subset(['a' => 1]));
});

it('fails with what the exporter shows', function (): void {
    Assert::assertThat(['a' => 1], new Subset(['a' => 2]));
});

it('ends a description\'s own sentence once', function (): void {
    Assert::assertThat(1, new Said());
});
```
