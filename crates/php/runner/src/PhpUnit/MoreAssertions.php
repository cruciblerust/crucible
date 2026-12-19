<?php

declare(strict_types=1);

namespace Crucible2\Runner\PhpUnit;

use ArrayAccess;
use Countable;
use Crucible2\Runner\Assertions;
use Crucible2\Runner\Export;

/** Additional PHPUnit-compatible assertions. */
trait MoreAssertions
{
    final public static function assertIsString(mixed $actual, string $message = ''): void
    {
        self::check(is_string($actual), get_debug_type($actual) . ' is string', $message);
    }

    final public static function assertIsNotString(mixed $actual, string $message = ''): void
    {
        self::check(!is_string($actual), get_debug_type($actual) . ' is not string', $message);
    }

    final public static function assertIsInt(mixed $actual, string $message = ''): void
    {
        self::check(is_int($actual), get_debug_type($actual) . ' is int', $message);
    }

    final public static function assertIsNotInt(mixed $actual, string $message = ''): void
    {
        self::check(!is_int($actual), get_debug_type($actual) . ' is not int', $message);
    }

    final public static function assertIsFloat(mixed $actual, string $message = ''): void
    {
        self::check(is_float($actual), get_debug_type($actual) . ' is float', $message);
    }

    final public static function assertIsNotFloat(mixed $actual, string $message = ''): void
    {
        self::check(!is_float($actual), get_debug_type($actual) . ' is not float', $message);
    }

    final public static function assertIsBool(mixed $actual, string $message = ''): void
    {
        self::check(is_bool($actual), get_debug_type($actual) . ' is bool', $message);
    }

    final public static function assertIsNotBool(mixed $actual, string $message = ''): void
    {
        self::check(!is_bool($actual), get_debug_type($actual) . ' is not bool', $message);
    }

    final public static function assertIsCallable(mixed $actual, string $message = ''): void
    {
        self::check(is_callable($actual), get_debug_type($actual) . ' is callable', $message);
    }

    final public static function assertIsNotCallable(mixed $actual, string $message = ''): void
    {
        self::check(!is_callable($actual), get_debug_type($actual) . ' is not callable', $message);
    }

    final public static function assertIsIterable(mixed $actual, string $message = ''): void
    {
        self::check(is_iterable($actual), get_debug_type($actual) . ' is iterable', $message);
    }

    final public static function assertIsNotIterable(mixed $actual, string $message = ''): void
    {
        self::check(!is_iterable($actual), get_debug_type($actual) . ' is not iterable', $message);
    }

    final public static function assertIsNumeric(mixed $actual, string $message = ''): void
    {
        self::check(is_numeric($actual), get_debug_type($actual) . ' is numeric', $message);
    }

    final public static function assertIsNotNumeric(mixed $actual, string $message = ''): void
    {
        self::check(!is_numeric($actual), get_debug_type($actual) . ' is not numeric', $message);
    }

    final public static function assertIsObject(mixed $actual, string $message = ''): void
    {
        self::check(is_object($actual), get_debug_type($actual) . ' is object', $message);
    }

    final public static function assertIsNotObject(mixed $actual, string $message = ''): void
    {
        self::check(!is_object($actual), get_debug_type($actual) . ' is not object', $message);
    }

    final public static function assertIsResource(mixed $actual, string $message = ''): void
    {
        self::check(is_resource($actual), get_debug_type($actual) . ' is resource', $message);
    }

    final public static function assertIsNotResource(mixed $actual, string $message = ''): void
    {
        self::check(!is_resource($actual), get_debug_type($actual) . ' is not resource', $message);
    }

    final public static function assertIsScalar(mixed $actual, string $message = ''): void
    {
        self::check(is_scalar($actual), get_debug_type($actual) . ' is scalar', $message);
    }

    final public static function assertIsNotScalar(mixed $actual, string $message = ''): void
    {
        self::check(!is_scalar($actual), get_debug_type($actual) . ' is not scalar', $message);
    }

    final public static function assertIsClosedResource(mixed $actual, string $message = ''): void
    {
        self::check(is_resource($actual) && get_resource_type($actual) === 'Unknown', 'the value is a closed resource', $message);
    }

    final public static function assertIsNotClosedResource(mixed $actual, string $message = ''): void
    {
        self::check(!(is_resource($actual) && get_resource_type($actual) === 'Unknown'), 'the value is not a closed resource', $message);
    }

    final public static function assertNotFalse(mixed $actual, string $message = ''): void
    {
        self::check($actual !== false, Export::value($actual) . ' is not false', $message);
    }

    final public static function assertNotInstanceOf(string $expected, mixed $actual, string $message = ''): void
    {
        self::check(!($actual instanceof $expected), get_debug_type($actual) . " is not an instance of {$expected}", $message);
    }

    final public static function assertGreaterThan(mixed $expected, mixed $actual, string $message = ''): void
    {
        self::check($actual > $expected, Export::value($actual) . ' is greater than ' . Export::value($expected), $message);
    }

    final public static function assertLessThan(mixed $expected, mixed $actual, string $message = ''): void
    {
        self::check($actual < $expected, Export::value($actual) . ' is less than ' . Export::value($expected), $message);
    }

    final public static function assertEqualsWithDelta(mixed $expected, mixed $actual, float $delta, string $message = ''): void
    {
        self::check(is_numeric($expected) && is_numeric($actual) && abs($actual - $expected) <= $delta, Export::value($actual) . ' equals ' . Export::value($expected) . " within {$delta}", $message);
    }

    final public static function assertNotEqualsWithDelta(mixed $expected, mixed $actual, float $delta, string $message = ''): void
    {
        self::check(!(is_numeric($expected) && is_numeric($actual) && abs($actual - $expected) <= $delta), Export::value($actual) . ' is not within ' . $delta . ' of ' . Export::value($expected), $message);
    }

    final public static function assertNotEqualsCanonicalizing(mixed $expected, mixed $actual, string $message = ''): void
    {
        self::check(self::canonical($expected) != self::canonical($actual), Export::value($actual) . ' does not equal ' . Export::value($expected) . ' in any order', $message);
    }

    final public static function assertNotEqualsIgnoringCase(mixed $expected, mixed $actual, string $message = ''): void
    {
        self::check(self::lowered($expected) != self::lowered($actual), Export::value($actual) . ' does not equal ' . Export::value($expected) . ' in any case', $message);
    }

    final public static function assertFinite(mixed $actual, string $message = ''): void
    {
        self::check(is_finite((float) $actual) && is_numeric($actual), Export::value($actual) . ' is finite', $message);
    }

    final public static function assertInfinite(mixed $actual, string $message = ''): void
    {
        self::check(is_float($actual) && is_infinite($actual), Export::value($actual) . ' is infinite', $message);
    }

    final public static function assertNan(mixed $actual, string $message = ''): void
    {
        self::check(is_float($actual) && is_nan($actual), Export::value($actual) . ' is NaN', $message);
    }

    final public static function assertNotCount(int $expectedCount, Countable|iterable $haystack, string $message = ''): void
    {
        $count = self::size($haystack);
        self::check($count !== $expectedCount, "the count is not {$expectedCount}", $message);
    }

    final public static function assertNotSameSize(Countable|iterable $expected, Countable|iterable $actual, string $message = ''): void
    {
        self::check(self::size($expected) !== self::size($actual), 'the sizes do not match', $message);
    }

    final public static function assertArrayNotHasKey(int|string $key, array|ArrayAccess $haystack, string $message = ''): void
    {
        $has = is_array($haystack) ? array_key_exists($key, $haystack) : $haystack->offsetExists($key);
        self::check(!$has, 'the array does not have the key ' . Export::value($key), $message);
    }

    final public static function assertObjectHasProperty(string $propertyName, object $object, string $message = ''): void
    {
        self::check(property_exists($object, $propertyName), get_debug_type($object) . " has property {$propertyName}", $message);
    }

    final public static function assertObjectNotHasProperty(string $propertyName, object $object, string $message = ''): void
    {
        self::check(!property_exists($object, $propertyName), get_debug_type($object) . " does not have property {$propertyName}", $message);
    }

    final public static function assertObjectEquals(object $expected, object $actual, string $message = ''): void
    {
        self::check($expected == $actual, Export::value($actual) . ' equals ' . Export::value($expected), $message);
    }

    final public static function assertObjectNotEquals(object $expected, object $actual, string $message = ''): void
    {
        self::check($expected != $actual, Export::value($actual) . ' does not equal ' . Export::value($expected), $message);
    }

    final public static function assertStringStartsWith(string $prefix, string $string, string $message = ''): void
    {
        self::check(str_starts_with($string, $prefix), Export::value($string) . ' starts with ' . Export::value($prefix), $message);
    }

    final public static function assertStringStartsNotWith(string $prefix, string $string, string $message = ''): void
    {
        self::check(!str_starts_with($string, $prefix), Export::value($string) . ' does not start with ' . Export::value($prefix), $message);
    }

    final public static function assertStringEndsWith(string $suffix, string $string, string $message = ''): void
    {
        self::check(str_ends_with($string, $suffix), Export::value($string) . ' ends with ' . Export::value($suffix), $message);
    }

    final public static function assertStringEndsNotWith(string $suffix, string $string, string $message = ''): void
    {
        self::check(!str_ends_with($string, $suffix), Export::value($string) . ' does not end with ' . Export::value($suffix), $message);
    }

    final public static function assertStringContainsStringIgnoringCase(string $needle, string $haystack, string $message = ''): void
    {
        self::check(mb_stripos($haystack, $needle) !== false, Export::value($haystack) . ' contains ' . Export::value($needle) . ' in any case', $message);
    }

    final public static function assertStringNotContainsStringIgnoringCase(string $needle, string $haystack, string $message = ''): void
    {
        self::check(mb_stripos($haystack, $needle) === false, Export::value($haystack) . ' does not contain ' . Export::value($needle) . ' in any case', $message);
    }

    final public static function assertStringContainsStringIgnoringLineEndings(string $needle, string $haystack, string $message = ''): void
    {
        self::check(str_contains(str_replace(["\r\n", "\r"], "\n", $haystack), str_replace(["\r\n", "\r"], "\n", $needle)), Export::value($haystack) . ' contains ' . Export::value($needle) . ' ignoring line endings', $message);
    }

    final public static function assertStringEqualsStringIgnoringLineEndings(string $expected, string $actual, string $message = ''): void
    {
        self::check(str_replace(["\r\n", "\r"], "\n", $expected) === str_replace(["\r\n", "\r"], "\n", $actual), Export::value($actual) . ' equals ' . Export::value($expected) . ' ignoring line endings', $message);
    }

    final public static function assertStringEqualsStringIgnoringWhitespace(string $expected, string $actual, string $message = ''): void
    {
        self::check(preg_replace('/\s+/', '', $expected) === preg_replace('/\s+/', '', $actual), Export::value($actual) . ' equals ' . Export::value($expected) . ' ignoring whitespace', $message);
    }

    final public static function assertStringNotEqualsStringIgnoringWhitespace(string $expected, string $actual, string $message = ''): void
    {
        self::check(preg_replace('/\s+/', '', $expected) !== preg_replace('/\s+/', '', $actual), Export::value($actual) . ' does not equal ' . Export::value($expected) . ' ignoring whitespace', $message);
    }

    final public static function assertMatchesRegularExpression(string $pattern, string $string, string $message = ''): void
    {
        self::check(preg_match($pattern, $string) === 1, Export::value($string) . " matches {$pattern}", $message);
    }

    final public static function assertDoesNotMatchRegularExpression(string $pattern, string $string, string $message = ''): void
    {
        self::check(preg_match($pattern, $string) !== 1, Export::value($string) . " does not match {$pattern}", $message);
    }

    final public static function assertFileExists(string $filename, string $message = ''): void
    {
        self::check(is_file($filename), "the file {$filename} exists", $message);
    }

    final public static function assertFileDoesNotExist(string $filename, string $message = ''): void
    {
        self::check(!is_file($filename), "the file {$filename} does not exist", $message);
    }

    final public static function assertDirectoryExists(string $directory, string $message = ''): void
    {
        self::check(is_dir($directory), "the directory {$directory} exists", $message);
    }

    final public static function assertDirectoryDoesNotExist(string $directory, string $message = ''): void
    {
        self::check(!is_dir($directory), "the directory {$directory} does not exist", $message);
    }

    final public static function assertFileEquals(string $expected, string $actual, string $message = ''): void
    {
        self::check(self::readFile($expected) === self::readFile($actual), Export::value($actual) . ' equals ' . Export::value($expected), $message);
    }

    final public static function assertFileNotEquals(string $expected, string $actual, string $message = ''): void
    {
        self::check(self::readFile($expected) !== self::readFile($actual), Export::value($actual) . ' does not equal ' . Export::value($expected), $message);
    }

    final public static function assertFileEqualsIgnoringCase(string $expected, string $actual, string $message = ''): void
    {
        self::check(mb_strtolower(self::readFile($expected)) === mb_strtolower(self::readFile($actual)), Export::value($actual) . ' equals ' . Export::value($expected) . ' in any case', $message);
    }

    final public static function assertFileEqualsCanonicalizing(string $expected, string $actual, string $message = ''): void
    {
        $a = preg_split('/\R/', self::readFile($expected)); $b = preg_split('/\R/', self::readFile($actual)); sort($a); sort($b);
        self::check($a === $b, Export::value($actual) . ' equals ' . Export::value($expected) . ' in any order', $message);
    }

    final public static function assertFileEqualsFileIgnoringWhitespace(string $expected, string $actual, string $message = ''): void
    {
        self::check(preg_replace('/\s+/', '', self::readFile($expected)) === preg_replace('/\s+/', '', self::readFile($actual)), Export::value($actual) . ' equals ' . Export::value($expected) . ' ignoring whitespace', $message);
    }

    final public static function assertFileIsReadable(string $file, string $message = ''): void
    {
        self::check(is_file($file) && is_readable($file), "the file {$file} is readable", $message);
    }

    final public static function assertFileIsNotReadable(string $file, string $message = ''): void
    {
        self::check(!(is_file($file) && is_readable($file)), "the file {$file} is not readable", $message);
    }

    final public static function assertFileIsWritable(string $file, string $message = ''): void
    {
        self::check(is_file($file) && is_writable($file), "the file {$file} is writable", $message);
    }

    final public static function assertFileIsNotWritable(string $file, string $message = ''): void
    {
        self::check(!(is_file($file) && is_writable($file)), "the file {$file} is not writable", $message);
    }

    final public static function assertDirectoryIsReadable(string $directory, string $message = ''): void
    {
        self::check(is_dir($directory) && is_readable($directory), "the directory {$directory} is readable", $message);
    }

    final public static function assertDirectoryIsNotReadable(string $directory, string $message = ''): void
    {
        self::check(!(is_dir($directory) && is_readable($directory)), "the directory {$directory} is not readable", $message);
    }

    final public static function assertDirectoryIsWritable(string $directory, string $message = ''): void
    {
        self::check(is_dir($directory) && is_writable($directory), "the directory {$directory} is writable", $message);
    }

    final public static function assertDirectoryIsNotWritable(string $directory, string $message = ''): void
    {
        self::check(!(is_dir($directory) && is_writable($directory)), "the directory {$directory} is not writable", $message);
    }

    final public static function assertContainsOnlyArray(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (!(is_array($v))) { self::check(false, 'the haystack contains only Array values', $message); } }
        self::check(true, 'the haystack contains only Array values', $message);
    }

    final public static function assertContainsNotOnlyArray(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (is_array($v)) { self::check(false, 'the haystack does not contain only Array values', $message); } }
        self::check(true, 'the haystack does not contain only Array values', $message);
    }

    final public static function assertContainsOnlyBool(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (!(is_bool($v))) { self::check(false, 'the haystack contains only Bool values', $message); } }
        self::check(true, 'the haystack contains only Bool values', $message);
    }

    final public static function assertContainsNotOnlyBool(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (is_bool($v)) { self::check(false, 'the haystack does not contain only Bool values', $message); } }
        self::check(true, 'the haystack does not contain only Bool values', $message);
    }

    final public static function assertContainsOnlyCallable(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (!(is_callable($v))) { self::check(false, 'the haystack contains only Callable values', $message); } }
        self::check(true, 'the haystack contains only Callable values', $message);
    }

    final public static function assertContainsNotOnlyCallable(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (is_callable($v)) { self::check(false, 'the haystack does not contain only Callable values', $message); } }
        self::check(true, 'the haystack does not contain only Callable values', $message);
    }

    final public static function assertContainsOnlyClosedResource(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (!(is_resource($v) && get_resource_type($v) === 'Unknown')) { self::check(false, 'the haystack contains only ClosedResource values', $message); } }
        self::check(true, 'the haystack contains only ClosedResource values', $message);
    }

    final public static function assertContainsNotOnlyClosedResource(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (is_resource($v) && get_resource_type($v) === 'Unknown') { self::check(false, 'the haystack does not contain only ClosedResource values', $message); } }
        self::check(true, 'the haystack does not contain only ClosedResource values', $message);
    }

    final public static function assertContainsOnlyFloat(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (!(is_float($v))) { self::check(false, 'the haystack contains only Float values', $message); } }
        self::check(true, 'the haystack contains only Float values', $message);
    }

    final public static function assertContainsNotOnlyFloat(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (is_float($v)) { self::check(false, 'the haystack does not contain only Float values', $message); } }
        self::check(true, 'the haystack does not contain only Float values', $message);
    }

    final public static function assertContainsOnlyInt(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (!(is_int($v))) { self::check(false, 'the haystack contains only Int values', $message); } }
        self::check(true, 'the haystack contains only Int values', $message);
    }

    final public static function assertContainsNotOnlyInt(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (is_int($v)) { self::check(false, 'the haystack does not contain only Int values', $message); } }
        self::check(true, 'the haystack does not contain only Int values', $message);
    }

    final public static function assertContainsOnlyIterable(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (!(is_iterable($v))) { self::check(false, 'the haystack contains only Iterable values', $message); } }
        self::check(true, 'the haystack contains only Iterable values', $message);
    }

    final public static function assertContainsNotOnlyIterable(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (is_iterable($v)) { self::check(false, 'the haystack does not contain only Iterable values', $message); } }
        self::check(true, 'the haystack does not contain only Iterable values', $message);
    }

    final public static function assertContainsOnlyNull(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (!(is_null($v))) { self::check(false, 'the haystack contains only Null values', $message); } }
        self::check(true, 'the haystack contains only Null values', $message);
    }

    final public static function assertContainsNotOnlyNull(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (is_null($v)) { self::check(false, 'the haystack does not contain only Null values', $message); } }
        self::check(true, 'the haystack does not contain only Null values', $message);
    }

    final public static function assertContainsOnlyNumeric(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (!(is_numeric($v))) { self::check(false, 'the haystack contains only Numeric values', $message); } }
        self::check(true, 'the haystack contains only Numeric values', $message);
    }

    final public static function assertContainsNotOnlyNumeric(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (is_numeric($v)) { self::check(false, 'the haystack does not contain only Numeric values', $message); } }
        self::check(true, 'the haystack does not contain only Numeric values', $message);
    }

    final public static function assertContainsOnlyObject(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (!(is_object($v))) { self::check(false, 'the haystack contains only Object values', $message); } }
        self::check(true, 'the haystack contains only Object values', $message);
    }

    final public static function assertContainsNotOnlyObject(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (is_object($v)) { self::check(false, 'the haystack does not contain only Object values', $message); } }
        self::check(true, 'the haystack does not contain only Object values', $message);
    }

    final public static function assertContainsOnlyResource(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (!(is_resource($v))) { self::check(false, 'the haystack contains only Resource values', $message); } }
        self::check(true, 'the haystack contains only Resource values', $message);
    }

    final public static function assertContainsNotOnlyResource(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (is_resource($v)) { self::check(false, 'the haystack does not contain only Resource values', $message); } }
        self::check(true, 'the haystack does not contain only Resource values', $message);
    }

    final public static function assertContainsOnlyScalar(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (!(is_scalar($v))) { self::check(false, 'the haystack contains only Scalar values', $message); } }
        self::check(true, 'the haystack contains only Scalar values', $message);
    }

    final public static function assertContainsNotOnlyScalar(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (is_scalar($v)) { self::check(false, 'the haystack does not contain only Scalar values', $message); } }
        self::check(true, 'the haystack does not contain only Scalar values', $message);
    }

    final public static function assertContainsOnlyString(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (!(is_string($v))) { self::check(false, 'the haystack contains only String values', $message); } }
        self::check(true, 'the haystack contains only String values', $message);
    }

    final public static function assertContainsNotOnlyString(iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        foreach ($items as $v) { if (is_string($v)) { self::check(false, 'the haystack does not contain only String values', $message); } }
        self::check(true, 'the haystack does not contain only String values', $message);
    }

    final public static function assertContainsOnlyInstancesOf(string $class, iterable $haystack, string $message = ''): void
    {
        foreach ($haystack as $v) { if (!$v instanceof $class) { self::check(false, "the haystack contains only instances of {$class}", $message); } }
        self::check(true, "the haystack contains only instances of {$class}", $message);
    }

    final public static function assertContainsEquals(mixed $needle, iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        self::check(in_array($needle, $items, false), Export::value($items) . ' contains an equal ' . Export::value($needle), $message);
    }

    final public static function assertNotContainsEquals(mixed $needle, iterable $haystack, string $message = ''): void
    {
        $items = is_array($haystack) ? $haystack : iterator_to_array($haystack, false);
        self::check(!in_array($needle, $items, false), Export::value($items) . ' does not contain an equal ' . Export::value($needle), $message);
    }

    final public static function assertJson(string $json, string $message = ''): void
    {
        self::check(json_validate($json), Export::value($json) . ' is valid JSON', $message);
    }

    final public static function assertJsonStringEqualsJsonString(string $expectedJson, string $actualJson, string $message = ''): void
    {
        self::check(json_decode($expectedJson, true) == json_decode($actualJson, true), Export::value($actualJson) . ' equals ' . Export::value($expectedJson), $message);
    }

    final public static function assertJsonStringNotEqualsJsonString(string $expectedJson, string $actualJson, string $message = ''): void
    {
        self::check(json_decode($expectedJson, true) != json_decode($actualJson, true), Export::value($actualJson) . ' does not equal ' . Export::value($expectedJson), $message);
    }

    final public static function assertJsonFileEqualsJsonFile(string $expectedFile, string $actualFile, string $message = ''): void
    {
        self::check(json_decode(self::readFile($expectedFile), true) == json_decode(self::readFile($actualFile), true), Export::value($actualFile) . ' equals ' . Export::value($expectedFile), $message);
    }

    final public static function assertJsonFileNotEqualsJsonFile(string $expectedFile, string $actualFile, string $message = ''): void
    {
        self::check(json_decode(self::readFile($expectedFile), true) != json_decode(self::readFile($actualFile), true), Export::value($actualFile) . ' does not equal ' . Export::value($expectedFile), $message);
    }

    final public static function assertJsonStringEqualsJsonFile(string $expectedFile, string $actualJson, string $message = ''): void
    {
        self::check(json_decode(self::readFile($expectedFile), true) == json_decode($actualJson, true), Export::value($actualJson) . ' equals ' . Export::value($expectedFile), $message);
    }

    final public static function assertJsonStringNotEqualsJsonFile(string $expectedFile, string $actualJson, string $message = ''): void
    {
        self::check(json_decode(self::readFile($expectedFile), true) != json_decode($actualJson, true), Export::value($actualJson) . ' does not equal ' . Export::value($expectedFile), $message);
    }

    final public static function assertXmlStringEqualsXmlString(string $expectedXml, string $actualXml, string $message = ''): void
    {
        $a = new \DOMDocument(); $b = new \DOMDocument(); $a->preserveWhiteSpace = false; $b->preserveWhiteSpace = false; $a->loadXML($expectedXml); $b->loadXML($actualXml);
        self::check($a->C14N() === $b->C14N(), 'the XML equals', $message);
    }

    final public static function assertXmlStringNotEqualsXmlString(string $expectedXml, string $actualXml, string $message = ''): void
    {
        $a = new \DOMDocument(); $b = new \DOMDocument(); $a->preserveWhiteSpace = false; $b->preserveWhiteSpace = false; $a->loadXML($expectedXml); $b->loadXML($actualXml);
        self::check($a->C14N() !== $b->C14N(), 'the XML does not equal', $message);
    }

    final public static function assertXmlFileEqualsXmlFile(string $expectedFile, string $actualFile, string $message = ''): void
    {
        $a = new \DOMDocument(); $b = new \DOMDocument(); $a->preserveWhiteSpace = false; $b->preserveWhiteSpace = false; $a->load(self::readFile($expectedFile)); $b->load(self::readFile($actualFile));
        self::check($a->C14N() === $b->C14N(), 'the XML files equal', $message);
    }

    final public static function assertXmlFileNotEqualsXmlFile(string $expectedFile, string $actualFile, string $message = ''): void
    {
        $a = new \DOMDocument(); $b = new \DOMDocument(); $a->preserveWhiteSpace = false; $b->preserveWhiteSpace = false; $a->load(self::readFile($expectedFile)); $b->load(self::readFile($actualFile));
        self::check($a->C14N() !== $b->C14N(), 'the XML files do not equal', $message);
    }

    final public static function assertMatchesShape(string $type, mixed $value, string $message = ''): void
    {
        $misfit = \Crucible2\Runner\Shape::misfit($type, $value);
        self::check($misfit === null, 'the value matches ' . $type . ($misfit === null ? '' : ': ' . $misfit), $message);
    }

    final public static function assertMatchesSnapshot(mixed $value, ?string $name = null, string $message = ''): void
    {
        \Crucible2\Runner\Snapshot::match($value, $name);
        Assertions::$count--;
        self::check(true, 'the value matches its snapshot', $message);
    }

    final public static function assertMatchesInlineSnapshot(mixed $value, ?string $expected = null, string $message = ''): void
    {
        \Crucible2\Runner\Snapshot::inline($value, $expected);
        Assertions::$count--;
        self::check(true, 'the value matches its inline snapshot', $message);
    }

    final public static function assertionCount(): int
    {
        return self::$count;
    }

    private static function readFile(string $path): string
    {
        $text = @file_get_contents($path);
        if ($text === false) {
            throw new \Crucible2\Runner\PhpUnit\ExpectationFailedException("Cannot read file {$path}");
        }
        return $text;
    }
}
