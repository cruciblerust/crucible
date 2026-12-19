<?php

declare(strict_types=1);

namespace Crucible2\Runner\PhpUnit;

use ArrayAccess;
use Countable;
use Crucible2\Runner\Assertions;
use Crucible2\Runner\Export;
use Crucible2\Runner\Skipped;

/**
 * Answers `PHPUnit\Framework\Assert`: the static assertions Laravel,
 * Hallmark and Laravents call, with the signatures of the PHPUnit version
 * Laravel names. Each counts one assertion and throws
 * ExpectationFailedException when it does not hold, its `$message` first.
 *
 * The set is what those packages call, measured over the vendor tree, the
 * calls through Laravel's TestResponseAssert proxy among them; a name
 * outside it is an error, never a pass.
 */
abstract class Assert
{
    use MoreAssertions;

    final public static function assertTrue(mixed $condition, string $message = ''): void
    {
        self::check($condition === true, Export::value($condition) . ' is true', $message);
    }

    final public static function assertFalse(mixed $condition, string $message = ''): void
    {
        self::check($condition === false, Export::value($condition) . ' is false', $message);
    }

    final public static function assertNotTrue(mixed $condition, string $message = ''): void
    {
        self::check($condition !== true, Export::value($condition) . ' is not true', $message);
    }

    final public static function assertNull(mixed $actual, string $message = ''): void
    {
        self::check($actual === null, Export::value($actual) . ' is null', $message);
    }

    final public static function assertNotNull(mixed $actual, string $message = ''): void
    {
        self::check($actual !== null, 'the value is not null', $message);
    }

    final public static function assertSame(mixed $expected, mixed $actual, string $message = ''): void
    {
        self::check($expected === $actual, Export::value($actual) . ' is identical to ' . Export::value($expected), $message);
    }

    final public static function assertNotSame(mixed $expected, mixed $actual, string $message = ''): void
    {
        self::check($expected !== $actual, Export::value($actual) . ' is not identical to ' . Export::value($expected), $message);
    }

    /** Equal as PHP's `==` has it: arrays by key and value in any order, objects of one class by property. */
    final public static function assertEquals(mixed $expected, mixed $actual, string $message = ''): void
    {
        self::check($expected == $actual, Export::value($actual) . ' equals ' . Export::value($expected), $message);
    }

    final public static function assertNotEquals(mixed $expected, mixed $actual, string $message = ''): void
    {
        self::check($expected != $actual, Export::value($actual) . ' does not equal ' . Export::value($expected), $message);
    }

    /** Equal as assertEquals has it once every string, at every depth, is lowercased. */
    final public static function assertEqualsIgnoringCase(mixed $expected, mixed $actual, string $message = ''): void
    {
        self::check(self::lowered($expected) == self::lowered($actual), Export::value($actual) . ' equals ' . Export::value($expected) . ' in any case', $message);
    }

    /** Equal once both are sorted by value, keys dropped, at every depth. */
    final public static function assertEqualsCanonicalizing(mixed $expected, mixed $actual, string $message = ''): void
    {
        self::check(self::canonical($expected) == self::canonical($actual), Export::value($actual) . ' equals ' . Export::value($expected) . ' in any order', $message);
    }

    /** @param Countable|iterable<mixed> $haystack */
    final public static function assertCount(int $expectedCount, Countable|iterable $haystack, string $message = ''): void
    {
        $count = self::size($haystack);
        self::check($count === $expectedCount, "the count is {$expectedCount}, it is {$count}", $message);
    }

    /**
     * @param Countable|iterable<mixed> $expected
     * @param Countable|iterable<mixed> $actual
     */
    final public static function assertSameSize(Countable|iterable $expected, Countable|iterable $actual, string $message = ''): void
    {
        $want = self::size($expected);
        $have = self::size($actual);
        self::check($want === $have, "the sizes match, {$have} against {$want}", $message);
    }

    final public static function assertEmpty(mixed $actual, string $message = ''): void
    {
        self::check(self::isEmpty($actual), Export::value($actual) . ' is empty', $message);
    }

    final public static function assertNotEmpty(mixed $actual, string $message = ''): void
    {
        self::check(!self::isEmpty($actual), Export::value($actual) . ' is not empty', $message);
    }

    final public static function assertInstanceOf(string $expected, mixed $actual, string $message = ''): void
    {
        self::check($actual instanceof $expected, get_debug_type($actual) . " is an instance of {$expected}", $message);
    }

    final public static function assertIsArray(mixed $actual, string $message = ''): void
    {
        self::check(is_array($actual), get_debug_type($actual) . ' is an array', $message);
    }

    /** @param array<array-key, mixed>|ArrayAccess<array-key, mixed> $array */
    final public static function assertArrayHasKey(int|string $key, array|ArrayAccess $array, string $message = ''): void
    {
        $has = is_array($array) ? array_key_exists($key, $array) : $array->offsetExists($key);
        self::check($has, 'the array has the key ' . Export::value($key), $message);
    }

    /** The needle is an element of the haystack, compared by identity. */
    final public static function assertContains(mixed $needle, iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        self::check(in_array($needle, $items, true), Export::value($items) . ' contains ' . Export::value($needle), $message);
    }

    /** The needle is no element of the haystack, compared by identity. */
    final public static function assertNotContains(mixed $needle, iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        self::check(!in_array($needle, $items, true), Export::value($items) . ' does not contain ' . Export::value($needle), $message);
    }

    final public static function assertStringContainsString(string $needle, string $haystack, string $message = ''): void
    {
        self::check(str_contains($haystack, $needle), Export::value($haystack) . ' contains ' . Export::value($needle), $message);
    }

    final public static function assertStringNotContainsString(string $needle, string $haystack, string $message = ''): void
    {
        self::check(!str_contains($haystack, $needle), Export::value($haystack) . ' does not contain ' . Export::value($needle), $message);
    }

    final public static function assertGreaterThanOrEqual(mixed $minimum, mixed $actual, string $message = ''): void
    {
        self::check($actual >= $minimum, Export::value($actual) . ' is at least ' . Export::value($minimum), $message);
    }

    final public static function assertLessThanOrEqual(mixed $maximum, mixed $actual, string $message = ''): void
    {
        self::check($actual <= $maximum, Export::value($actual) . ' is at most ' . Export::value($maximum), $message);
    }

    /** The constraint judges the value, and counts as its own count() of assertions. */
    final public static function assertThat(mixed $value, Constraint $constraint, string $message = ''): void
    {
        Assertions::$count += count($constraint);
        $constraint->evaluate($value, $message);
    }

    final public static function fail(string $message = ''): never
    {
        throw new AssertionFailedError($message);
    }

    final public static function markTestSkipped(string $message = ''): never
    {
        throw new Skipped($message);
    }

    final public static function getCount(): int
    {
        return Assertions::$count;
    }

    private static function check(bool $holds, string $what, string $message): void
    {
        Assertions::$count++;
        if (!$holds) {
            throw new ExpectationFailedException(($message === '' ? '' : $message . "\n") . "Expected that {$what}.");
        }
    }

    /** @param Countable|iterable<mixed> $value */
    private static function size(Countable|iterable $value): int
    {
        return is_countable($value) ? count($value) : iterator_count($value);
    }

    private static function isEmpty(mixed $value): bool
    {
        return $value instanceof Countable ? count($value) === 0 : empty($value);
    }

    private static function lowered(mixed $value): mixed
    {
        return match (true) {
            is_string($value) => mb_strtolower($value),
            is_array($value)  => array_map(self::lowered(...), $value),
            default           => $value,
        };
    }

    private static function canonical(mixed $value): mixed
    {
        if (!is_array($value)) {
            return $value;
        }
        $value = array_map(self::canonical(...), $value);
        sort($value);

        return $value;
    }
}
