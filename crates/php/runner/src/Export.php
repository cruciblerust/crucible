<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use BackedEnum;
use UnitEnum;

/** A value as a failure message shows it: short, one line, its type plain. */
final class Export
{
    private const int LIMIT = 300;

    public static function value(mixed $value): string
    {
        $text = match (true) {
            $value === null       => 'null',
            is_bool($value)       => $value ? 'true' : 'false',
            is_string($value)     => json_encode($value, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_INVALID_UTF8_SUBSTITUTE),
            is_int($value)        => (string) $value,
            is_float($value)      => var_export($value, true),
            $value instanceof BackedEnum => $value::class . '::' . $value->name,
            $value instanceof UnitEnum   => $value::class . '::' . $value->name,
            is_object($value)     => $value::class . ' object',
            is_array($value)      => self::array($value),
            default               => get_debug_type($value),
        };

        return strlen((string) $text) > self::LIMIT ? substr((string) $text, 0, self::LIMIT) . '…' : (string) $text;
    }

    /** @param array<array-key, mixed> $array */
    private static function array(array $array): string
    {
        $parts = [];
        $list  = array_is_list($array);
        foreach ($array as $key => $item) {
            $parts[] = ($list ? '' : self::value($key) . ' => ') . self::value($item);
        }

        return '[' . implode(', ', $parts) . ']';
    }
}
