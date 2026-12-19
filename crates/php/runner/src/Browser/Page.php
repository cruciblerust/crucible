<?php

declare(strict_types=1);

namespace Crucible2\Runner\Browser;

use Crucible2\Runner\AssertionFailed;
use Crucible2\Runner\Assertions;
use Crucible2\Runner\Binary;

/**
 * A page crucible drives, in Crucible's browser vocabulary. Each call is one Playwright call
 * crucible makes on the page or its main frame (`browser:ask call`), with Crucible's wait
 * budget of 5 s on what waits for an element; waiting for the network to go quiet is
 * crucible's (`idle`). An interaction or an assertion returns the page, so a test is one
 * chain.
 */
final class Page
{
    /** How long an element or a navigation is waited for, in ms. */
    private const int TIMEOUT = 5_000;

    /** Tries for a screenshot the renderer was too busy to paint, 250 ms apart. */
    private const int SCREENSHOT_TRIES = 3;

    public function __construct(public readonly string $guid) {}

    public function navigate(string $url): self
    {
        $this->frame('goto', ['url' => $url, 'waitUntil' => 'load']);

        return $this;
    }

    public function click(string $target): self
    {
        $this->frame('click', ['selector' => Selector::element($target)]);

        return $this;
    }

    /** Presses each key in turn on the field: "Enter", "Alt+KeyF". */
    public function keys(string $field, string ...$keys): self
    {
        foreach ($keys as $key) {
            $this->frame('press', ['selector' => Selector::field($field), 'key' => $key]);
        }

        return $this;
    }

    /** Sets the field's value, what it held first gone. */
    public function fill(string $field, string $value): self
    {
        $this->frame('fill', ['selector' => Selector::field($field), 'value' => $value]);

        return $this;
    }

    public function type(string $field, string $value): self
    {
        return $this->fill($field, $value);
    }

    /** Types the text one key at a time, `$delayMs` apart. */
    public function typeSlowly(string $field, string $value, int $delayMs = 100): self
    {
        $this->frame('type', ['selector' => Selector::field($field), 'text' => $value, 'delay' => $delayMs]);

        return $this;
    }

    /** Chooses the option whose value or label is `$option`. */
    public function select(string $field, string $option): self
    {
        $this->frame('selectOption', ['selector' => Selector::field($field), 'options' => [['valueOrLabel' => $option]]]);

        return $this;
    }

    public function hover(string $target): self
    {
        $this->frame('hover', ['selector' => Selector::element($target)]);

        return $this;
    }

    public function drag(string $from, string $to): self
    {
        $this->frame('dragAndDrop', ['source' => Selector::element($from), 'target' => Selector::element($to)]);

        return $this;
    }

    public function url(): string
    {
        $url = $this->script('location.href');

        return is_string($url) ? $url : '';
    }

    /** The value of a JavaScript expression in the page: an array for an array or an object. */
    public function script(string $expression): mixed
    {
        $result = $this->call('frame', 'evaluateExpression', [
            'expression' => $expression,
            'isFunction' => false,
            'arg'        => ['value' => ['v' => 'undefined'], 'handles' => []],
        ]);

        return is_array($result['value'] ?? null) ? self::value($result['value']) : null;
    }

    /** The page as a PNG. */
    public function screenshot(): string
    {
        for ($try = 1; ; $try++) {
            try {
                $result = $this->call('page', 'screenshot', ['timeout' => self::TIMEOUT, 'type' => 'png']);
                break;
            } catch (ProtocolError $busy) {
                if ($try >= self::SCREENSHOT_TRIES || !str_contains($busy->getMessage(), 'Unable to capture screenshot')) {
                    throw $busy;
                }
                usleep(250_000);
            }
        }

        return (string) base64_decode((string) ($result['binary'] ?? ''), true);
    }

    public function screenshotTo(string $path): string
    {
        file_put_contents($path, $this->screenshot());

        return $path;
    }

    public function resize(int $width, int $height): self
    {
        $this->call('page', 'setViewportSize', ['viewportSize' => ['width' => $width, 'height' => $height]]);

        return $this;
    }

    public function waitFor(string $target): self
    {
        $this->frame('waitForSelector', ['selector' => Selector::element($target)]);

        return $this;
    }

    /**
     * Waits until no request the page made is open, and none has been for `$quietSeconds`;
     * after `$timeoutSeconds` the page never went quiet, which is an error.
     */
    public function waitForNetworkIdle(float $quietSeconds = 0.25, float $timeoutSeconds = 5.0): self
    {
        Binary::browser('idle', ['page' => $this->guid, 'quiet' => $quietSeconds, 'timeout' => $timeoutSeconds]);

        return $this;
    }

    /** @return list<string> the messages of the errors the page's scripts did not catch */
    public function javaScriptErrors(): array
    {
        return array_values(array_map('strval', (array) (Binary::browser('errors', ['page' => $this->guid])['errors'] ?? [])));
    }

    public function assertPresent(string $target): self
    {
        if (!$this->present($target)) {
            throw new AssertionFailed("Expected the page to hold {$target}, and nothing in it matches.");
        }
        Assertions::$count++;

        return $this;
    }

    public function assertNotPresent(string $target): self
    {
        if ($this->present($target)) {
            throw new AssertionFailed("Expected the page not to hold {$target}, and it does.");
        }
        Assertions::$count++;

        return $this;
    }

    public function assertNoJavaScriptErrors(): self
    {
        $errors = $this->javaScriptErrors();
        if ($errors !== []) {
            throw new AssertionFailed("Expected no error from the page's scripts, and it had:\n" . implode("\n", $errors));
        }
        Assertions::$count++;

        return $this;
    }

    /** The Inertia component named by the page's data-page attribute. */
    public function assertInertiaComponent(string $component): self
    {
        $actual = $this->script("(() => { const el = document.querySelector('[data-page]'); if (!el) return null; try { return (JSON.parse(el.getAttribute('data-page')) || {}).component ?? null; } catch (e) { return null; } })()");
        Assertions::$count++;
        if ($actual !== $component) {
            throw new AssertionFailed('Expected Inertia component ' . json_encode($component) . ', got ' . json_encode($actual) . '.');
        }

        return $this;
    }

    /** One Inertia prop, by dot path, equal to `$expected`. */
    public function assertInertiaProp(string $path, mixed $expected): self
    {
        $keys = array_values(array_filter(explode('.', $path), static fn (string $k): bool => $k !== ''));
        $access = 'data.props';
        foreach ($keys as $key) {
            $access .= '?.[' . json_encode($key) . ']';
        }
        $actual = $this->script("(() => { const el = document.querySelector('[data-page]'); if (!el) return null; let data; try { data = JSON.parse(el.getAttribute('data-page')); } catch (e) { return null; } const out = {$access}; return out === undefined ? null : out; })()");
        Assertions::$count++;
        if ($actual != $expected) {
            throw new AssertionFailed('Expected Inertia prop ' . $path . ' to equal ' . json_encode($expected) . ', got ' . json_encode($actual) . '.');
        }

        return $this;
    }

    /** Clicks the element whose text contains `$text`, as Livewire's wireClick helper does. */
    public function wireClick(string $text): self
    {
        $needle = json_encode($text);
        $found = $this->script("(() => { const text = {$needle}; const els = Array.from(document.querySelectorAll('[wire\\:click], button, a')); const el = els.find((e) => (e.textContent || '').includes(text)); if (!el) return false; el.click(); return true; })()");
        Assertions::$count++;
        if ($found !== true) {
            throw new AssertionFailed('Expected an element matching ' . json_encode($text) . ' to click.');
        }

        return $this;
    }

    /** The value bound to a Livewire `wire:model` field equals `$expected`. */
    public function assertWireSet(string $name, mixed $expected): self
    {
        $wanted = json_encode($name);
        $actual = $this->script("(() => { const want = {$wanted}; const els = Array.from(document.querySelectorAll('[wire\\:model], [wire\\:model\\.defer], [wire\\:model\\.live]')); const el = els.find((e) => e.getAttribute('wire:model') === want || e.getAttribute('wire:model.defer') === want || e.getAttribute('wire:model.live') === want); if (!el) return null; return el.type === 'checkbox' ? el.checked : el.value; })()");
        Assertions::$count++;
        if ($actual != $expected) {
            throw new AssertionFailed('Expected wire:model ' . $name . ' to be ' . json_encode($expected) . ', got ' . json_encode($actual) . '.');
        }

        return $this;
    }

    /** Whether anything matches now, with no wait. */
    private function present(string $target): bool
    {
        $result = $this->call('frame', 'evalOnSelectorAll', [
            'selector'   => Selector::element($target),
            'expression' => 'els => els.length > 0',
            'isFunction' => true,
            'arg'        => ['value' => ['v' => 'undefined'], 'handles' => []],
        ]);

        return ($result['value']['b'] ?? false) === true;
    }

    /**
     * A call on the main frame that waits, with the wait budget.
     *
     * @param array<string, mixed> $params
     *
     * @return array<string, mixed>
     */
    private function frame(string $method, array $params): array
    {
        return $this->call('frame', $method, [...$params, 'timeout' => self::TIMEOUT]);
    }

    /**
     * @param 'frame'|'page'       $on
     * @param array<string, mixed> $params
     *
     * @return array<string, mixed>
     */
    private function call(string $on, string $method, array $params): array
    {
        $answer = Binary::browser('call', ['page' => $this->guid, 'on' => $on, 'method' => $method, 'params' => $params]);

        return is_array($answer['result'] ?? null) ? $answer['result'] : [];
    }

    /**
     * A value as Playwright writes it: `s`, `n`, `b`, `v` (null or undefined), `a` a list,
     * `o` an object of `{k, v}`.
     *
     * @param array<string, mixed> $value
     */
    private static function value(array $value): mixed
    {
        return match (true) {
            array_key_exists('s', $value) => $value['s'],
            array_key_exists('n', $value) => $value['n'],
            array_key_exists('b', $value) => $value['b'],
            array_key_exists('a', $value) => array_map(static fn (mixed $item): mixed => is_array($item) ? self::value($item) : null, (array) $value['a']),
            array_key_exists('o', $value) => array_column(
                array_map(static fn (array $entry): array => ['k' => $entry['k'], 'v' => is_array($entry['v'] ?? null) ? self::value($entry['v']) : null], (array) $value['o']),
                'v',
                'k',
            ),
            default => null,
        };
    }
}
