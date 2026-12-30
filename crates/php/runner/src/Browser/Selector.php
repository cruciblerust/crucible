<?php

declare(strict_types=1);

namespace Crucible2\Runner\Browser;

/**
 * How a test names an element, read into a selector: `@name` is the element whose
 * `data-test` is that name; CSS, an explicit selector engine (`role=`, `text=`, `css=`, ...),
 * or the name of an HTML element stays as written; anything else is the element showing that
 * text. A `>>` chain normalizes each part on its own. A form field named by a bare word is the
 * element with that `name`, else that `id`, else that `data-test`.
 */
final class Selector
{
    /** HTML element names a test may write bare, meaning the elements and not their text. */
    private const array ELEMENTS = [
        'a', 'abbr', 'address', 'area', 'article', 'aside', 'audio', 'b', 'blockquote', 'body', 'br',
        'button', 'canvas', 'caption', 'code', 'col', 'colgroup', 'datalist', 'dd', 'details', 'dialog',
        'div', 'dl', 'dt', 'em', 'fieldset', 'figcaption', 'figure', 'footer', 'form', 'h1', 'h2', 'h3',
        'h4', 'h5', 'h6', 'header', 'hr', 'i', 'iframe', 'img', 'input', 'label', 'legend', 'li', 'main',
        'map', 'mark', 'nav', 'ol', 'optgroup', 'option', 'output', 'p', 'picture', 'pre', 'progress',
        'q', 'section', 'select', 'small', 'span', 'strong', 'summary', 'sup', 'table', 'tbody', 'td',
        'template', 'textarea', 'tfoot', 'th', 'thead', 'time', 'tr', 'u', 'ul', 'video',
    ];

    /** Selector engines that keep their own syntax instead of being read as text. */
    private const array ENGINES = [
        'css', 'text', 'role', 'id', 'xpath', 'data-test', 'data-testid', 'data-test-id',
        'label', 'placeholder', 'alt', 'title', 'testid', 'test-id',
        'nth', 'visible', 'has-text', 'text-is', 'text-matches',
    ];

    public static function element(string $target): string
    {
        return implode(' >> ', array_map(self::part(...), self::split($target)));
    }

    /**
     * Splits a `>>` chain outside quotes, leaving a `>>` in an attribute value or a
     * quoted text selector to that part.
     *
     * @return list<string>
     */
    private static function split(string $selector): array
    {
        $parts = [];
        $start = 0;
        $length = strlen($selector);
        $quote = null;
        for ($i = 0; $i < $length; $i++) {
            $character = $selector[$i];
            if ($character === '\\') {
                $i++;
                continue;
            }
            if ($quote !== null) {
                if ($character === $quote) {
                    $quote = null;
                }
                continue;
            }
            if ($character === '"' || $character === "'" || $character === '`') {
                $prefix = substr($selector, $start, $i - $start);
                if (preg_match('/^\s*text\s*=(.*)$/s', $prefix, $text) !== 1 || ($text[1] ?? '') === '') {
                    $quote = $character;
                }
                continue;
            }
            if ($character === '>' && ($selector[$i + 1] ?? '') === '>') {
                $parts[] = trim(substr($selector, $start, $i - $start));
                $i++;
                $start = $i + 1;
            }
        }
        $parts[] = trim(substr($selector, $start));

        return $parts;
    }

    private static function part(string $target): string
    {
        if (preg_match('/^@([\w-]+)$/', $target, $name) === 1) {
            return '[data-test="' . $name[1] . '"]';
        }
        if (preg_match('/^([a-zA-Z][\w-]*)\s*=/', $target, $engine) === 1 && in_array(strtolower($engine[1]), self::ENGINES, true)) {
            return $target;
        }
        if (in_array(strtolower($target), self::ELEMENTS, true) || preg_match('/^[.#\[]|[>~+:\[\]]/', $target) === 1) {
            return $target;
        }

        return 'text=' . $target;
    }

    public static function field(string $field): string
    {
        if (preg_match('/^[\w-]+$/', $field) !== 1) {
            return self::element($field);
        }
        $quoted = str_replace(['\\', '"'], ['\\\\', '\\"'], $field);

        return "[name=\"{$quoted}\"], #{$field}, [data-test=\"{$quoted}\"]";
    }
}
