<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use LogicException;

/**
 * The merged frontmatter context of the test document being run: root and
 * ancestor scope frontmatter, the document's own frontmatter, and the cell's
 * overrides. `meta($key, $default)` reads it from tests and hooks.
 */
final class Context
{
    /** @var array<string, mixed> */
    private static array $values = [];

    /** @param array<string, mixed> $values */
    public static function set(array $values): void
    {
        self::$values = $values;
    }

    public static function get(?string $key = null, mixed $default = null): mixed
    {
        if ($key === null) {
            return self::$values;
        }
        $value = self::$values;
        foreach (explode('.', $key) as $part) {
            if (!is_array($value) || !array_key_exists($part, $value)) {
                if ($default instanceof \Closure) {
                    return $default();
                }

                return $default;
            }
            $value = $value[$part];
        }

        return $value;
    }

    /**
     * Merge two frontmatter arrays: maps merge recursively, lists and scalars
     * replace.
     *
     * @param array<string, mixed> $base
     * @param array<string, mixed> $over
     *
     * @return array<string, mixed>
     */
    public static function merge(array $base, array $over): array
    {
        foreach ($over as $key => $value) {
            $base[$key] = is_array($value) && is_array($base[$key] ?? null) && !array_is_list($value) && !array_is_list($base[$key])
                ? self::merge($base[$key], $value)
                : $value;
        }

        return $base;
    }

    /**
     * Turn a merged frontmatter array into the context tests read: its keys,
     * with `vars` entries promoted to names of their own.
     *
     * @param array<string, mixed> $meta
     *
     * @return array<string, mixed>
     */
    public static function values(array $meta): array
    {
        $vars = $meta['vars'] ?? null;
        unset($meta['vars']);
        if ($vars !== null && !is_array($vars)) {
            throw new LogicException('frontmatter `vars` is no mapping');
        }
        if (is_array($vars)) {
            $meta = self::merge($meta, $vars);
        }

        return $meta;
    }
}
