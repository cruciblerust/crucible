<?php

declare(strict_types=1);

namespace Crucible2\Runner\Observe;

use Closure;

/**
 * A value as the narrowest PHPStan type that names it: `positive-int`,
 * `non-empty-string`, `class-string<\Foo>`, `non-empty-list<…>`, `array{…}`.
 * Bounded, so a large value costs a bounded string: an array's first 16
 * items are read, a shape names at most 12 keys, and three levels down an
 * array is `non-empty-array<mixed>`.
 */
final class Values
{
    private const int ITEMS = 16;

    private const int SHAPE = 12;

    private const int DEPTH = 3;

    private const string NAME = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_\\';

    public static function of(mixed $value, int $depth = 0): string
    {
        return match (true) {
            $value === null           => 'null',
            is_bool($value)           => $value ? 'true' : 'false',
            is_int($value)            => $value > 0 ? 'positive-int' : ($value === 0 ? '0' : 'negative-int'),
            is_float($value)          => 'float',
            is_string($value)         => self::string($value),
            is_array($value)          => self::array($value, $depth),
            $value instanceof Closure => '\Closure',
            is_object($value)         => '\\' . self::className($value),
            default                   => 'resource',
        };
    }

    /** @param list<string> $types */
    private static function union(array $types): string
    {
        $types = array_values(array_unique($types));
        sort($types);

        return implode('|', $types);
    }

    private static function string(string $value): string
    {
        if ($value === '') {
            return "''";
        }
        // Only a string spelled as a class name can be one, and only a loaded class is asked: asking loads.
        if (strspn($value, self::NAME) === strlen($value)
            && (class_exists($value, false) || interface_exists($value, false) || enum_exists($value, false) || trait_exists($value, false))) {
            return 'class-string<\\' . ltrim($value, '\\') . '>';
        }

        return 'non-empty-string';
    }

    /** An anonymous class reads as what it extends or implements, as PHPStan names it. */
    private static function className(object $value): string
    {
        $class = $value::class;
        if (!str_contains($class, '@anonymous')) {
            return $class;
        }
        $parent = get_parent_class($value);
        if ($parent !== false) {
            return $parent;
        }
        $interfaces = class_implements($value);

        return $interfaces === [] ? 'object' : array_values($interfaces)[0];
    }

    /** @param array<array-key, mixed> $value */
    private static function array(array $value, int $depth): string
    {
        if ($value === []) {
            return 'array{}';
        }
        if ($depth >= self::DEPTH) {
            return array_is_list($value) ? 'non-empty-list<mixed>' : 'non-empty-array<mixed>';
        }
        $items  = array_slice($value, 0, self::ITEMS, true);
        $values = array_map(static fn (mixed $item): string => self::of($item, $depth + 1), array_values($items));
        if (array_is_list($value)) {
            return 'non-empty-list<' . self::union($values) . '>';
        }
        $keys = array_keys($value);
        if (count($value) <= self::SHAPE && array_filter($keys, is_int(...)) === []) {
            $parts = [];
            foreach ($value as $key => $item) {
                $name    = preg_match('/^[A-Za-z_]\w*$/', (string) $key) === 1 ? (string) $key : var_export((string) $key, true);
                $parts[] = $name . ': ' . self::of($item, $depth + 1);
            }

            return 'array{' . implode(', ', $parts) . '}';
        }
        $kinds = array_map(static fn (int|string $key): string => is_int($key) ? 'int' : 'string', array_keys($items));

        return 'non-empty-array<' . self::union($kinds) . ', ' . self::union($values) . '>';
    }
}
