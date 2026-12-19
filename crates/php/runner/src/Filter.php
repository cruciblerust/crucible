<?php

declare(strict_types=1);

namespace Crucible2\Runner;

/**
 * `--filter`, as Crucible reads it: a pattern that parses as a regular
 * expression is used as it is; anything else is a case-insensitive part of
 * the name, `*` standing for any run of characters. Matched against the
 * test's id, `<file>::<describe > ... > name>#<row>`.
 */
final class Filter
{
    private readonly string $pattern;

    /** @var list<string> */
    private readonly array $excludes;

    /** @param list<string> $excludes patterns that must not match */
    public function __construct(string $filter, array $excludes = [])
    {
        $compile = static function (string $text): string {
            if (@preg_match($text, '') !== false) {
                return $text;
            }
            $parts = array_map(static fn (string $part): string => preg_quote($part, '/'), explode('*', $text));
            return '/' . implode('.*', $parts) . '/i';
        };
        $this->pattern = $compile($filter);
        $this->excludes = array_map($compile, $excludes);
    }

    public function matches(string $id): bool
    {
        if (preg_match($this->pattern, $id) !== 1) {
            return false;
        }
        foreach ($this->excludes as $exclude) {
            if (preg_match($exclude, $id) === 1) {
                return false;
            }
        }
        return true;
    }
}
