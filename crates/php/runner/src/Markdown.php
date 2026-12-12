<?php

declare(strict_types=1);

namespace Crucible2\Runner;

/**
 * A .crucible.md file as PHP: the lines inside its ```php fences, in order,
 * and a blank line for every other line, so line N of the PHP is line N of
 * the Markdown and an error points at the line the author wrote. The prose
 * is for the reader; only the fenced code runs.
 *
 * A fence opens with ```php alone on its line and closes with ``` alone,
 * both at column 0: the one form the files crucible reads use.
 */
final class Markdown
{
    public static function toPhp(string $markdown): string
    {
        $lines = explode("\n", str_replace("\r\n", "\n", $markdown));
        $inside = false;
        $php = [];

        foreach ($lines as $line) {
            if (!$inside && preg_match('/^```php[ \t]*$/', $line) === 1) {
                $inside = true;
                $php[]  = '';
            } elseif ($inside && preg_match('/^```[ \t]*$/', $line) === 1) {
                $inside = false;
                $php[]  = '';
            } else {
                $php[] = $inside ? $line : '';
            }
        }

        // Line 1 is prose in every such file, so the open tag takes its place.
        $php[0] = '<?php ' . $php[0];

        return implode("\n", $php);
    }

    /**
     * The step each line is under: the text of the nearest ATX heading above it when that
     * heading starts with `Step`, else null. A heading inside any fence is code, not a heading.
     *
     * @return array<int, ?string> by line number, from 1
     */
    public static function steps(string $markdown): array
    {
        $steps  = [];
        $fenced = false;
        $step   = null;
        foreach (explode("\n", str_replace("\r\n", "\n", $markdown)) as $at => $line) {
            if (str_starts_with($line, '```')) {
                $fenced = !$fenced;
            } elseif (!$fenced && preg_match('/^#{1,6}[ \t]+(.*?)[ \t#]*$/', $line, $heading) === 1) {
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
}
