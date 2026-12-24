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
     * The document's execution plan by heading: each H2 opens a group that
     * is independent of the others, each H3 a step that runs in document
     * order within its group. Lines before the first H2 (the H1, frontmatter
     * and any intro) are the shared `prologue`. Code directly under an H2,
     * before its first H3, is the group's `intro` step. Deeper headings stay
     * in the step above. A heading inside a fence or frontmatter is not one.
     *
     * Ids are `[a-z0-9-]+` slugs of the heading, `group` / `step` when it has
     * none; a group id repeated in the document and a step id repeated in its
     * group get `-2`, `-3`. A step's id is prefixed by its group's: `api/list`.
     * Line numbers are 1-based; a fence's `start` and `end` are its first and
     * last code lines. Only `php` fences are listed.
     *
     * @return array{
     *     prologue: ?array{start: int, end: int},
     *     groups: list<array{id: string, heading: string, line: int, end: int, steps: list<array{id: string, heading: string, line: int, end: int, fences: list<array{start: int, end: int, indent: int}>}>}>
     * }
     */
    public static function plan(string $markdown): array
    {
        $lines  = self::lines($markdown);
        $total  = count($lines);
        $from   = 0;
        if (trim($lines[0]) === '---') {
            for ($i = 1; $i < $total; $i++) {
                if (in_array(trim($lines[$i]), ['---', '...'], true)) {
                    $from = $i + 1;
                    break;
                }
            }
        }

        $groups  = [];
        $seen    = [];
        $first   = null;
        $fence   = null;
        $g       = null;
        $s       = null;
        $closeStep = static function (int $last) use (&$groups, &$g, &$s): void {
            if ($s !== null && $g !== null) {
                $s['end']          = $last;
                $groups[$g]['steps'][] = $s;
            }
            $s = null;
        };
        $closeGroup = static function (int $last) use (&$groups, &$g, &$closeStep): void {
            $closeStep($last);
            if ($g !== null) {
                $groups[$g]['end'] = $last;
            }
        };
        $unique = static function (string $base, array &$taken): string {
            $id = $base;
            for ($n = 2; isset($taken[$id]); $n++) {
                $id = $base . '-' . $n;
            }
            $taken[$id] = true;

            return $id;
        };
        $stepIds = [];

        for ($i = $from; $i < $total; $i++) {
            $line = $lines[$i];
            if ($fence !== null) {
                if (self::closes($line, $fence)) {
                    if ($fence['php'] && $s !== null && $i > $fence['at'] + 1) {
                        $s['fences'][] = ['start' => $fence['at'] + 2, 'end' => $i, 'indent' => $fence['indent']];
                    }
                    $fence = null;
                }
                continue;
            }
            $open = self::opening($line);
            if ($open !== null) {
                $fence       = $open;
                $fence['at'] = $i;
                if ($g !== null && $s === null) {
                    $s = ['id' => $groups[$g]['id'] . '/intro', 'heading' => $groups[$g]['heading'], 'line' => $groups[$g]['line'], 'end' => 0, 'fences' => []];
                }
                continue;
            }
            if (preg_match('/^ {0,3}(#{1,6})[ \t]+(.*?)[ \t#]*$/', $line, $match) !== 1) {
                continue;
            }
            $level   = strlen($match[1]);
            $heading = trim($match[2]);
            if ($level === 2) {
                $first ??= $i;
                $closeGroup($i);
                $id       = $unique(self::slug($heading) ?: 'group', $seen);
                $groups[] = ['id' => $id, 'heading' => $heading, 'line' => $i + 1, 'end' => 0, 'steps' => []];
                $g        = array_key_last($groups);
                $stepIds  = [];
                $s        = null;
            } elseif ($level === 3 && $g !== null) {
                $closeStep($i);
                $step = $unique(self::slug($heading) ?: 'step', $stepIds);
                $s    = ['id' => $groups[$g]['id'] . '/' . $step, 'heading' => $heading, 'line' => $i + 1, 'end' => 0, 'fences' => []];
            } elseif ($level === 1 && $g !== null) {
                // A new H1 ends the groups above; what follows is no group's.
                $closeGroup($i);
                $g = null;
            }
        }
        $closeGroup($total);

        // An intro with no code is not a step.
        foreach ($groups as &$group) {
            $group['steps'] = array_values(array_filter(
                $group['steps'],
                static fn(array $step): bool => !str_ends_with($step['id'], '/intro') || $step['fences'] !== [],
            ));
        }
        unset($group);

        return [
            'prologue' => $first === null ? ($total > 0 ? ['start' => 1, 'end' => $total] : null) : ($first > 0 ? ['start' => 1, 'end' => $first] : null),
            'groups'   => $groups,
        ];
    }

    /**
     * The unit each line belongs to, by line number from 1: the id of the H2
     * group (see plan()) it is in, else `prologue`.
     *
     * @return array<int, string>
     */
    public static function unitsByLine(string $markdown): array
    {
        $units = [];
        foreach (self::plan($markdown)['groups'] as $group) {
            for ($line = $group['line']; $line <= $group['end']; $line++) {
                $units[$line] = $group['id'];
            }
        }
        $total = count(self::lines($markdown));
        for ($line = 1; $line <= $total; $line++) {
            $units[$line] ??= 'prologue';
        }

        return $units;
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

    /**
     * Parse a YAML frontmatter block at the top of a Markdown document into
     * the flat engine map (`crucible:` controls plus `meta:` context). Old
     * flat frontmatter is refused with a pointer to BREAKING-CHANGES.md. A block
     * that opens and never closes, or a malformed line, throws.
     *
     * @return array<string, mixed>
     */
    public static function frontmatter(string $markdown): array
    {
        $lines = self::lines($markdown);
        if (($lines[0] ?? null) === null || trim($lines[0]) !== '---') {
            return [];
        }
        $end = null;
        for ($i = 1, $count = count($lines); $i < $count; $i++) {
            if (in_array(trim($lines[$i]), ['---', '...'], true)) {
                $end = $i;
                break;
            }
        }
        if ($end === null) {
            throw new \LogicException('frontmatter opens with --- and never closes');
        }
        $items = [];
        foreach (array_slice($lines, 1, $end - 1) as $raw) {
            $text = rtrim($raw);
            $trimmed = trim($text);
            if ($trimmed === '' || str_starts_with($trimmed, '#')) {
                continue;
            }
            $indent = strlen($text) - strlen(ltrim($text, ' '));
            $items[] = ['indent' => $indent, 'text' => ltrim($text, ' ')];
        }
        if ($items === []) {
            return [];
        }
        $at = 0;
        $value = self::yamlBlock($items, $at, $items[0]['indent']);
        if ($at !== count($items)) {
            throw new \LogicException('frontmatter has a line at an unexpected indentation: ' . $items[$at]['text']);
        }
        if (!is_array($value) || array_is_list($value)) {
            throw new \LogicException('frontmatter is no mapping of keys to values');
        }

        return self::normalizeFrontmatter($value);
    }

    /** Engine keys allowed under `crucible:` in frontmatter (and under a cell's override). */
    private const TOP_KEYS = ['uses', 'datasets', 'group', 'skip', 'alone', 'tags', 'refs', 'vars', 'fixtures', 'cells', 'cache', 'js_runner'];
    private const CELL_KEYS = ['uses', 'datasets', 'group', 'skip', 'alone', 'tags', 'refs', 'vars', 'fixtures'];
    private const OLD_CONTROL_KEYS = ['uses', 'datasets', 'group', 'skip', 'alone', 'tags', 'refs', 'vars', 'fixtures', 'cells', 'cache', 'js_runner'];
    private const LEGACY_DECLARATION_KEYS = ['bootstrap', 'declare', 'source', 'ini', 'environment', 'coverage', 'checks', 'impact', 'js', 'browser', 'plugins', 'cacheDirectory', 'tests', 'typeTests', 'compat'];
    private const RESERVED_META_KEYS = ['uses', 'datasets', 'group', 'skip', 'alone', 'tags', 'refs', 'vars', 'fixtures', 'cells', 'cache', 'js_runner', 'crucible', 'meta'];

    /**
     * Turn the namespaced frontmatter (`crucible:` controls, `meta:` custom
     * context) into the flat map the runner reads. Old flat frontmatter is
     * refused by name.
     *
     * @param array<string, mixed> $raw
     *
     * @return array<string, mixed>
     */
    private static function normalizeFrontmatter(array $raw): array
    {
        if ($raw === []) {
            return [];
        }
        foreach (array_keys($raw) as $key) {
            if (is_string($key) && in_array($key, self::LEGACY_DECLARATION_KEYS, true)) {
                unset($raw[$key]);
            }
        }
        if ($raw === []) {
            return [];
        }
        foreach ($raw as $key => $_) {
            if (!is_string($key)) {
                throw new \LogicException('frontmatter is no mapping of keys to values');
            }
            if ($key === 'crucible' || $key === 'meta') {
                continue;
            }
            if (in_array($key, self::OLD_CONTROL_KEYS, true)) {
                throw new \LogicException("frontmatter uses the old flat shape (found `{$key}`): put engine keys under `crucible:` and custom context under `meta:` — see BREAKING-CHANGES.md");
            }
            throw new \LogicException("frontmatter key `{$key}` is not allowed at the top level: custom context belongs under `meta:` — see BREAKING-CHANGES.md");
        }
        if (array_key_exists('meta', $raw) && $raw['meta'] === null) {
            throw new \LogicException('frontmatter `meta` is no mapping of context keys');
        }
        $meta = $raw['meta'] ?? [];
        if (!is_array($meta) || ($meta !== [] && array_is_list($meta))) {
            throw new \LogicException('frontmatter `meta` is no mapping of context keys');
        }
        foreach (array_keys($meta) as $key) {
            if (!is_string($key)) {
                throw new \LogicException('frontmatter `meta` keys are strings');
            }
            if (in_array($key, self::RESERVED_META_KEYS, true)) {
                throw new \LogicException("frontmatter meta key `{$key}` is reserved; put it under `crucible:` instead");
            }
        }
        if (array_key_exists('crucible', $raw) && $raw['crucible'] === null) {
            throw new \LogicException('frontmatter `crucible` is no mapping of controls');
        }
        $controls = $raw['crucible'] ?? [];
        if (!is_array($controls) || ($controls !== [] && array_is_list($controls))) {
            throw new \LogicException('frontmatter `crucible` is no mapping of controls');
        }
        self::validateControls($controls, true);
        $flat = $meta;
        foreach ($controls as $key => $value) {
            $flat[$key] = $value;
        }

        return $flat;
    }

    /**
     * @param array<string, mixed> $controls
     */
    private static function validateControls(array $controls, bool $top): void
    {
        $allowed = $top ? self::TOP_KEYS : self::CELL_KEYS;
        foreach ($controls as $key => $value) {
            if (!is_string($key) || !in_array($key, $allowed, true)) {
                throw new \LogicException("frontmatter `crucible.{$key}` is not a known control");
            }
            switch ($key) {
                case 'uses':
                case 'group':
                    $list = is_string($value) && $key === 'group' ? [$value] : $value;
                    if (!is_array($list) || !array_is_list($list)) {
                        throw new \LogicException("frontmatter `crucible.{$key}` is no list of names");
                    }
                    foreach ($list as $item) {
                        if (!is_string($item) || $item === '') {
                            throw new \LogicException("frontmatter `crucible.{$key}` names an empty or non-string value");
                        }
                    }
                    break;
                case 'datasets':
                case 'refs':
                case 'vars':
                case 'fixtures':
                    if (!is_array($value) || ($value !== [] && array_is_list($value))) {
                        throw new \LogicException("frontmatter `crucible.{$key}` is no mapping");
                    }
                    break;
                case 'tags':
                    $list = is_string($value) ? [$value] : $value;
                    if (!is_array($list) || !array_is_list($list)) {
                        throw new \LogicException('frontmatter `crucible.tags` is no string or list of strings');
                    }
                    foreach ($list as $item) {
                        if (!is_string($item)) {
                            throw new \LogicException('frontmatter `crucible.tags` is no string or list of strings');
                        }
                    }
                    break;
                case 'skip':
                    if (!is_bool($value) && !is_string($value)) {
                        throw new \LogicException('frontmatter `crucible.skip` is neither true/false nor a reason');
                    }
                    break;
                case 'alone':
                case 'cache':
                    if (!is_bool($value)) {
                        throw new \LogicException("frontmatter `crucible.{$key}` is neither true nor false");
                    }
                    break;
                case 'js_runner':
                    if (!is_string($value) || $value === '') {
                        throw new \LogicException('frontmatter `crucible.js_runner` is no runner name');
                    }
                    break;
                case 'cells':
                    if (!is_array($value) || ($value !== [] && array_is_list($value))) {
                        throw new \LogicException('frontmatter `crucible.cells` is no mapping');
                    }
                    foreach ($value as $anchor => $override) {
                        if (!is_array($override) || ($override !== [] && array_is_list($override))) {
                            throw new \LogicException("frontmatter `crucible.cells.{$anchor}` is no mapping");
                        }
                        self::validateControls($override, false);
                    }
                    break;
            }
        }
    }

    /**
     * @param list<array{indent: int, text: string}> $items
     *
     * @return mixed
     */
    private static function yamlBlock(array $items, int &$at, int $indent): mixed
    {
        if ($at >= count($items)) {
            return null;
        }
        $first = $items[$at]['text'];
        if ($indent > $items[$at]['indent'] || $items[$at]['indent'] !== $indent) {
            throw new \LogicException('frontmatter indentation is inconsistent');
        }
        if (str_starts_with($first, '- ') || $first === '-') {
            $list = [];
            while ($at < count($items) && $items[$at]['indent'] === $indent && (str_starts_with($items[$at]['text'], '- ') || $items[$at]['text'] === '-')) {
                $rest = trim(substr($items[$at]['text'], 1));
                $at++;
                if ($rest === '') {
                    if ($at < count($items) && $items[$at]['indent'] > $indent) {
                        $list[] = self::yamlBlock($items, $at, $items[$at]['indent']);
                    } else {
                        $list[] = null;
                    }
                } else {
                    $list[] = self::yamlValue($rest);
                }
            }
            if ($at < count($items) && $items[$at]['indent'] > $indent) {
                throw new \LogicException('frontmatter has an unexpected indented line under a list: ' . $items[$at]['text']);
            }

            return $list;
        }

        $map = [];
        while ($at < count($items) && $items[$at]['indent'] === $indent && !str_starts_with($items[$at]['text'], '- ')) {
            $text = $items[$at]['text'];
            $colon = self::yamlColon($text);
            if ($colon === null) {
                throw new \LogicException("frontmatter line is no `key: value`: {$text}");
            }
            $key = trim(substr($text, 0, $colon));
            if ($key === '') {
                throw new \LogicException("frontmatter line has no key: {$text}");
            }
            if ((str_starts_with($key, '"') && str_ends_with($key, '"')) || (str_starts_with($key, "'") && str_ends_with($key, "'"))) {
                $key = (string) self::yamlValue($key);
            }
            $rest = trim(substr($text, $colon + 1));
            $at++;
            if ($rest === '') {
                if ($at < count($items) && $items[$at]['indent'] > $indent) {
                    $map[$key] = self::yamlBlock($items, $at, $items[$at]['indent']);
                } else {
                    $map[$key] = null;
                }
            } else {
                $map[$key] = self::yamlValue($rest);
            }
        }
        if ($at < count($items) && $items[$at]['indent'] > $indent) {
            throw new \LogicException('frontmatter has an unexpected indented line: ' . $items[$at]['text']);
        }

        return $map;
    }

    private static function yamlColon(string $text): ?int
    {
        $quote = null;
        $depth = 0;
        for ($i = 0, $len = strlen($text); $i < $len; $i++) {
            $ch = $text[$i];
            if ($quote !== null) {
                if ($ch === '\\' && $quote === '"') {
                    $i++;
                } elseif ($ch === $quote) {
                    $quote = null;
                }
                continue;
            }
            if ($ch === '"' || $ch === "'") {
                $quote = $ch;
            } elseif ($ch === '[' || $ch === '{') {
                $depth++;
            } elseif ($ch === ']' || $ch === '}') {
                $depth = max(0, $depth - 1);
            } elseif ($ch === ':' && $depth === 0) {
                return $i;
            }
        }

        return null;
    }

    private static function yamlValue(string $text): mixed
    {
        $text = trim($text);
        if ($text === '' || $text === 'null' || $text === '~') {
            return null;
        }
        if (($text === 'true') || ($text === 'false')) {
            return $text === 'true';
        }
        if (str_starts_with($text, '[') && str_ends_with($text, ']')) {
            $inner = trim(substr($text, 1, -1));
            if ($inner === '') {
                return [];
            }

            return array_map(static fn (string $part): mixed => self::yamlValue($part), self::yamlSplit($inner));
        }
        if (str_starts_with($text, '{') && str_ends_with($text, '}')) {
            $inner = trim(substr($text, 1, -1));
            $map   = [];
            if ($inner === '') {
                return $map;
            }
            foreach (self::yamlSplit($inner) as $part) {
                $colon = self::yamlColon($part);
                if ($colon === null) {
                    throw new \LogicException("frontmatter flow map entry is no `key: value`: {$part}");
                }
                $key = trim(substr($part, 0, $colon));
                if ((str_starts_with($key, '"') && str_ends_with($key, '"')) || (str_starts_with($key, "'") && str_ends_with($key, "'"))) {
                    $key = (string) self::yamlValue($key);
                }
                $map[$key] = self::yamlValue(substr($part, $colon + 1));
            }

            return $map;
        }
        if (str_starts_with($text, '"') && str_ends_with($text, '"') && strlen($text) >= 2) {
            $decoded = json_decode($text);
            if (is_string($decoded)) {
                return $decoded;
            }
        }
        if (str_starts_with($text, "'") && str_ends_with($text, "'") && strlen($text) >= 2) {
            return str_replace("''", "'", substr($text, 1, -1));
        }
        if (preg_match('/^-?\d+$/', $text) === 1) {
            return (int) $text;
        }
        if (preg_match('/^-?(?:\d+\.\d*|\d*\.\d+)(?:[eE][-+]?\d+)?$/', $text) === 1) {
            return (float) $text;
        }

        return $text;
    }

    /**
     * Split a flow value at top-level commas, respecting quotes and brackets.
     *
     * @return list<string>
     */
    private static function yamlSplit(string $text): array
    {
        $parts = [];
        $start = 0;
        $quote = null;
        $depth = 0;
        for ($i = 0, $len = strlen($text); $i < $len; $i++) {
            $ch = $text[$i];
            if ($quote !== null) {
                if ($ch === '\\' && $quote === '"') {
                    $i++;
                } elseif ($ch === $quote) {
                    $quote = null;
                }
                continue;
            }
            if ($ch === '"' || $ch === "'") {
                $quote = $ch;
            } elseif ($ch === '[' || $ch === '{') {
                $depth++;
            } elseif ($ch === ']' || $ch === '}') {
                $depth = max(0, $depth - 1);
            } elseif ($ch === ',' && $depth === 0) {
                $parts[] = trim(substr($text, $start, $i - $start));
                $start = $i + 1;
            }
        }
        $parts[] = trim(substr($text, $start));

        return array_values(array_filter($parts, static fn (string $part): bool => $part !== ''));
    }
}
