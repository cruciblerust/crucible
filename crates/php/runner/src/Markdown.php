<?php

declare(strict_types=1);

namespace Crucible2\Runner;

/**
 * A .crucible.md file as PHP: the lines inside its ```php fences, in order,
 * and a blank line for every other line, so line N of the PHP is line N of
 * the Markdown and an error points at the line the author wrote. The prose
 * is for the reader; only the fenced code runs.
 *
 * Fences follow CommonMark: three or more backticks or tildes, up to three
 * spaces of indent, the info string's first word `php` (case-insensitive),
 * closed by a fence of the same character at least as long. A block's own
 * leading `<?php` is blanked, so a block copied from a PHP file keeps the
 * Markdown's line numbers.
 *
 * A document may hold more than one test file (D-211): a heading with its own
 * code is one, and a fence whose first non-blank line is `@file Name`
 * opens another under the same heading. Each cell compiles on its own, with
 * shared definitions (functions and classes) in document order. A document
 * with a single cell keeps the one-file ids it always had.
 */
final class Markdown
{
    public static function toPhp(string $markdown): string
    {
        return self::compile($markdown);
    }

    /**
     * The test files a Markdown document holds, each with the code fences
     * that belong to it. Anchors are `[a-z0-9-]+`, unique in the document,
     * from the `@file` name, else the heading, else `top`; a repeat gets
     * `-2`, `-3`. A document with a `Step` heading stays one cell: its
     * headings are Crucible's steps, not file boundaries.
     *
     * @return list<array{anchor: string, heading: string, fences: list<array{start: int, end: int, indent: int}>}>
     */
    public static function cells(string $markdown): array
    {
        $lines = self::lines($markdown);
        $step  = false;
        $fence = null;
        foreach ($lines as $line) {
            if ($fence !== null) {
                if (self::closes($line, $fence)) {
                    $fence = null;
                }
                continue;
            }
            $open = self::opening($line);
            if ($open !== null) {
                $fence = $open;
                continue;
            }
            if (preg_match('/^ {0,3}#{1,6}[ \t]+Step\b/', $line) === 1) {
                $step = true;
                break;
            }
        }
        if ($step) {
            $heading = '';
            foreach ($lines as $line) {
                if ($fence !== null) {
                    if (self::closes($line, $fence)) {
                        $fence = null;
                    }
                    continue;
                }
                $open = self::opening($line);
                if ($open !== null) {
                    $fence = $open;
                    if ($fence['php']) {
                        $fence['php'] = true;
                    }
                    continue;
                }
                if (preg_match('/^ {0,3}#{1,6}[ \t]+(.*)$/', $line, $m) === 1 && $heading === '') {
                    $heading = trim($m[1]);
                    break;
                }
            }
            $all = self::fencesOf($markdown);
            if ($all === []) {
                return [];
            }

            return [['anchor' => self::slug($heading) ?: 'top', 'heading' => $heading, 'fences' => $all]];
        }

        $seen = [];
        $out  = [];
        self::scan($lines, $out, $seen);

        return $out;
    }

    /**
     * The PHP for one test file of a document: only that cell's fences, with
     * every line keeping its Markdown number.
     *
     * @param array{anchor: string, heading: string, fences: list<array{start: int, end: int, indent: int}>} $cell
     */
    public static function compileCell(string $markdown, array $cell): string
    {
        return self::compile($markdown, $cell['fences']);
    }

    /**
     * The step each line is under: the text of the nearest ATX heading above
     * it when that heading starts with `Step`, else null. A heading inside
     * any fence is code, not a heading.
     *
     * @return array<int, ?string> by line number, from 1
     */
    public static function steps(string $markdown): array
    {
        $steps  = [];
        $fence  = null;
        $step   = null;
        foreach (self::lines($markdown) as $at => $line) {
            if ($fence !== null) {
                if (self::closes($line, $fence)) {
                    $fence = null;
                }
            } elseif (($open = self::opening($line)) !== null) {
                $fence = $open;
            } elseif (preg_match('/^ {0,3}#{1,6}[ \t]+(.*?)[ \t#]*$/', $line, $heading) === 1) {
                $step = preg_match('/^Step\b/', $heading[1]) === 1 ? $heading[1] : null;
            }
            $steps[$at + 1] = $step;
        }

        return $steps;
    }

    /**
     * The PHP with `__FILE__` and `__DIR__` spelled as the Markdown file's
     * own path and directory, since code run by eval() would see the runner's.
     * Each constant stays on its line, so line numbers still match.
     */
    public static function located(string $php, string $path): string
    {
        $out = '';
        foreach (token_get_all($php) as $token) {
            $out .= match (is_array($token) ? $token[0] : null) {
                T_FILE  => var_export($path, true),
                T_DIR   => var_export(dirname($path), true),
                default => is_array($token) ? $token[1] : $token,
            };
        }

        return $out;
    }

    /**
     * Compile the document's php fences, or only the listed fence ranges.
     *
     * @param ?list<array{start: int, end: int, indent: int}> $ranges 0-based inclusive line ranges
     */
    private static function compile(string $markdown, ?array $ranges = null): string
    {
        $lines = self::lines($markdown);
        $out   = array_fill(0, count($lines), '');
        $fence = null;
        foreach ($lines as $index => $line) {
            if ($fence === null) {
                $fence = self::opening($line);
                if ($fence !== null) {
                    $fence['start'] = $index + 1;
                    $fence['included'] = $ranges === null;
                }
                continue;
            }
            if (self::closes($line, $fence)) {
                $fence = null;
                continue;
            }
            if ($fence['php']) {
                $included = $fence['included'];
                if (!$included && $ranges !== null) {
                    foreach ($ranges as $range) {
                        if ($index >= $range['start'] && $index <= $range['end']) {
                            $included = true;
                            break;
                        }
                    }
                }
                if ($included) {
                    $code  = self::unindented($line, $fence['indent']);
                    $opens = !$fence['started'] && trim($code) === '<?php';
                    if (trim($code) !== '') {
                        $fence['started'] = true;
                    }
                    $out[$index] = $opens ? '' : $code;
                }
            }
        }
        if ($out === []) {
            $out = [''];
        }
        $out[0] = '<?php';

        return implode("\n", $out);
    }

    /**
     * Walk the document once, splitting it into cells.
     *
     * @param list<string> $lines
     * @param list<array{anchor: string, heading: string, fences: list<array{start: int, end: int, indent: int}>}> $out
     * @param array<string, true> $seen
     */
    private static function scan(array $lines, array &$out, array &$seen): void
    {
        $fence   = null;
        $current = null;
        $heading = '';
        $flush   = static function () use (&$out, &$current): void {
            if ($current !== null && $current['fences'] !== []) {
                $out[] = $current;
            }
            $current = null;
        };
        $make = static function (string $heading, ?string $marker) use (&$seen): array {
            $base    = self::slug($marker ?? $heading);
            $base    = $base === '' ? 'top' : $base;
            $anchor  = $base;
            $ordinal = 2;
            while (isset($seen[$anchor])) {
                $anchor = $base . '-' . $ordinal++;
            }
            $seen[$anchor] = true;

            return ['anchor' => $anchor, 'heading' => $heading, 'fences' => []];
        };

        foreach ($lines as $index => $line) {
            if ($fence !== null) {
                if (self::closes($line, $fence)) {
                    if ($fence['php']) {
                        $marker = self::markerOf($fence['lines']);
                        if ($marker !== null) {
                            $flush();
                            $current = $make($heading, $marker);
                        } elseif ($current === null) {
                            $current = $make($heading, null);
                        }
                        if ($fence['start'] <= $index - 1) {
                            $current['fences'][] = [
                                'start'  => $fence['start'],
                                'end'    => $index - 1,
                                'indent' => $fence['indent'],
                            ];
                        }
                    }
                    $fence = null;
                } else {
                    $fence['lines'][] = self::unindented($line, $fence['indent']);
                }
                continue;
            }

            $open = self::opening($line);
            if ($open !== null) {
                $fence           = $open;
                $fence['start']  = $index + 1;
                $fence['lines']  = [];
                continue;
            }

            if (preg_match('/^ {0,3}#{1,6}[ \t]+(.*?)[ \t#]*$/', $line, $match) === 1) {
                $text = trim($match[1]);
                if (preg_match('/^Step\b/', $text) !== 1) {
                    $flush();
                    $heading = $text;
                }
            }
        }

        if ($fence !== null && $fence['php']) {
            $marker = self::markerOf($fence['lines']);
            if ($marker !== null) {
                $flush();
                $current = $make($heading, $marker);
            } elseif ($current === null) {
                $current = $make($heading, null);
            }
            if ($fence['start'] <= count($lines) - 1) {
                $current['fences'][] = [
                    'start'  => $fence['start'],
                    'end'    => count($lines) - 1,
                    'indent' => $fence['indent'],
                ];
            }
        }
        $flush();
    }

    /**
     * @return list<array{start: int, end: int, indent: int}>
     */
    private static function fencesOf(string $markdown): array
    {
        $lines = self::lines($markdown);
        $out   = [];
        $fence = null;
        foreach ($lines as $index => $line) {
            if ($fence === null) {
                $open = self::opening($line);
                if ($open !== null) {
                    $fence         = $open;
                    $fence['start'] = $index + 1;
                }
                continue;
            }
            if (self::closes($line, $fence)) {
                if ($fence['php'] && $fence['start'] <= $index - 1) {
                    $out[] = ['start' => $fence['start'], 'end' => $index - 1, 'indent' => $fence['indent']];
                }
                $fence = null;
            }
        }
        if ($fence !== null && $fence['php'] && $fence['start'] <= count($lines) - 1) {
            $out[] = ['start' => $fence['start'], 'end' => count($lines) - 1, 'indent' => $fence['indent']];
        }

        return $out;
    }

    /** @return list<string> */
    private static function lines(string $markdown): array
    {
        return array_map(self::withoutReturn(...), explode("\n", $markdown));
    }

    /**
     * A CommonMark fence opening: up to three spaces, three or more backticks
     * or tildes, then the info string. A backtick fence's info string holds
     * no backtick.
     *
     * @return ?array{char: string, length: int, indent: int, language: string, php: bool, started: bool}
     */
    private static function opening(string $line): ?array
    {
        if (preg_match('/^( {0,3})(`{3,}|~{3,})(.*)$/', $line, $match) !== 1) {
            return null;
        }
        $char = $match[2][0];
        if ($char === '`' && str_contains($match[3], '`')) {
            return null;
        }
        $info = trim($match[3]);
        $word = preg_match('/^(\S+)/', $info, $first) === 1 ? strtolower($first[1]) : '';

        return [
            'char'     => $char,
            'length'   => strlen($match[2]),
            'indent'   => strlen($match[1]),
            'language' => $word,
            'php'      => $word === 'php',
            'started'  => false,
        ];
    }

    /**
     * @param array{char: string, length: int} $fence
     */
    private static function closes(string $line, array $fence): bool
    {
        $indent = strspn($line, ' ');
        if ($indent > 3) {
            return false;
        }
        $rest = substr($line, $indent);
        $run  = strspn($rest, $fence['char']);

        return $run >= $fence['length'] && trim(substr($rest, $run)) === '';
    }

    private static function unindented(string $line, int $indent): string
    {
        return substr($line, min($indent, strspn($line, ' ')));
    }

    private static function withoutReturn(string $line): string
    {
        return str_ends_with($line, "\r") ? substr($line, 0, -1) : $line;
    }

    /**
     * @param list<string> $codeLines
     */
    private static function markerOf(array $codeLines): ?string
    {
        foreach ($codeLines as $line) {
            $trimmed = trim($line);
            if ($trimmed === '') {
                continue;
            }
            if (preg_match('/^\/\*\*\s*@file\s+(.+?)\s*\*\/$/', $trimmed, $match) === 1) {
                $name = trim($match[1]);

                return $name === '' ? null : $name;
            }

            return null;
        }

        return null;
    }

    private static function slug(string $text): string
    {
        $slug = preg_replace('/[^a-z0-9]+/', '-', strtolower($text));

        return trim($slug ?? '', '-');
    }
}
