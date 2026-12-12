<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use Error;

/**
 * arch(): a rule about the source's classes, judged when its test runs.
 *
 * `->expect()` names what the rule is about (Arch::matching's patterns); each
 * call after it is a rule that must hold of every class it names. A rule that
 * names no class fails, as does one stating no rule: a renamed namespace must
 * not leave a green test enforcing nothing. A rule crucible does not judge
 * errors with its name. Every class that breaks a rule is named.
 */
final class ArchCall
{
    private const array JUDGED = ['toOnlyBeUsedIn', 'toUseStrictTypes', 'toBeFinal'];

    /** @var list<string> */
    private array $targets = [];

    /** @var list<array{string, list<string>}> each rule and its patterns */
    private array $rules = [];

    public function __construct(TestCall $test)
    {
        // The runner binds a body to the test case, so the rule is captured, not $this.
        $rule       = $this;
        $test->body = static fn (): null => $rule->judge();
    }

    /** @param string|list<string> ...$targets */
    public function expect(string|array ...$targets): self
    {
        $this->targets = [...$this->targets, ...self::flat($targets)];

        return $this;
    }

    /** @param list<string|list<string>> $arguments */
    public function __call(string $name, array $arguments): self
    {
        $this->rules[] = [$name, self::flat($arguments)];

        return $this;
    }

    public function judge(): null
    {
        $about = implode(', ', $this->targets);
        if ($this->rules === []) {
            throw new AssertionFailed('An arch rule states what holds after ->expect(): this one states nothing.');
        }
        foreach ($this->rules as [$rule]) {
            if (!in_array($rule, self::JUDGED, true)) {
                throw new Error("crucible does not judge {$rule} yet: it judges toOnlyBeUsedIn, toUseStrictTypes and toBeFinal.");
            }
        }

        $classes = Arch::classes();
        $targets = self::union($this->targets);
        if ($targets === []) {
            throw new AssertionFailed("Nothing in the source matches {$about}: a rule about no class enforces nothing.");
        }

        foreach ($this->rules as [$rule, $patterns]) {
            Assertions::$count++;
            [$expected, $broken] = match ($rule) {
                'toOnlyBeUsedIn'   => ['to be used only in ' . implode(', ', $patterns), self::usedOutside($classes, $targets, self::union($patterns))],
                'toUseStrictTypes' => ['to use strict types', array_map(
                    static fn (string $key): string => "{$classes[$key]['name']} does not ({$classes[$key]['file']})",
                    array_filter($targets, static fn (string $key): bool => !$classes[$key]['strict']),
                )],
                'toBeFinal' => ['to be final', array_map(
                    static fn (string $key): string => "{$classes[$key]['name']} is not",
                    array_filter($targets, static fn (string $key): bool => !$classes[$key]['final']),
                )],
            };
            if ($broken !== []) {
                throw new AssertionFailed("Expected {$about} {$expected}.\n" . implode("\n", $broken));
            }
        }

        return null;
    }

    /**
     * Each class outside `$allowed` that uses one of `$targets`, other than itself.
     *
     * @param array<string, array{name: string, uses: list<string>}> $classes
     * @param list<string> $targets
     * @param list<string> $allowed
     * @return list<string>
     */
    private static function usedOutside(array $classes, array $targets, array $allowed): array
    {
        $broken = [];
        foreach ($classes as $key => $class) {
            if (in_array($key, $allowed, true)) {
                continue;
            }
            foreach (array_intersect($class['uses'], $targets) as $used) {
                if ($used !== $key) {
                    $broken[] = "{$class['name']} uses {$classes[$used]['name']}";
                }
            }
        }

        return $broken;
    }

    /**
     * @param list<string> $patterns
     * @return list<string>
     */
    private static function union(array $patterns): array
    {
        $keys = [];
        foreach ($patterns as $pattern) {
            $keys = [...$keys, ...Arch::matching($pattern)];
        }

        return array_values(array_unique($keys));
    }

    /**
     * @param array<array-key, mixed> $arguments
     * @return list<string>
     */
    private static function flat(array $arguments): array
    {
        $flat = [];
        array_walk_recursive($arguments, static function (mixed $value) use (&$flat): void {
            $flat[] = (string) $value;
        });

        return $flat;
    }
}
