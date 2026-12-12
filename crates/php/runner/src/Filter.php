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

    public function __construct(string $filter)
    {
        if (@preg_match($filter, '') !== false) {
            $this->pattern = $filter;

            return;
        }
        $parts         = array_map(static fn (string $part): string => preg_quote($part, '/'), explode('*', $filter));
        $this->pattern = '/' . implode('.*', $parts) . '/i';
    }

    public function matches(string $id): bool
    {
        return preg_match($this->pattern, $id) === 1;
    }
}
