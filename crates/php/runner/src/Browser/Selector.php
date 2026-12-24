<?php

declare(strict_types=1);

namespace Crucible2\Runner\Browser;

/**
 * How a test names an element, read into a Playwright selector: `@name` is the element
 * whose `data-test` is that name; CSS, or the name of an HTML element, stays CSS; anything
 * else is the element showing that text. A Playwright engine selector (`role=button[name="Save"]`,
 * `text=`, `css=`, `xpath=`) and a chain (`form >> role=button`) pass through as written. A form field named by a bare word is the element
 * with that `name`, else that `id`, else that `data-test`.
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

    public static function element(string $target): string
    {
        if (preg_match('/^@([\w-]+)$/', $target, $name) === 1) {
            return '[data-test="' . $name[1] . '"]';
        }
        if (preg_match('/^(role|text|css|xpath|id|data-testid)=|\s>>\s/', $target) === 1) {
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
