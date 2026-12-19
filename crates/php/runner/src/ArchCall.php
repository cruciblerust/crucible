<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use Error;

/**
 * arch(): a rule about the source's classes, judged when its test runs.
 * `->expect()` names what the rule is about; each call after it is a rule
 * that must hold of every class it names. `ignoring()` subtracts classes.
 */
final class ArchCall
{
    private const array JUDGED = [
        'toUse', 'toOnlyUse', 'toUseNothing', 'toOnlyBeUsedIn', 'toBeUsedInNothing',
        'toUseStrictTypes', 'toUseStrictEquality', 'toBeFinal', 'toBeReadonly', 'toBeAbstract',
        'toBeInterfaces', 'toBeClasses', 'toBeTraits', 'toBeEnums', 'toBeIntBackedEnums',
        'toBeStringBackedEnums', 'toExtend', 'toImplement', 'toExtendNothing', 'toImplementNothing',
        'toUseTrait', 'toHaveSuffix', 'toHaveMethodsDocumented', 'toHavePropertiesDocumented',
    ];

    /** @var list<string> */
    private array $targets = [];

    /** @var list<string> */
    private array $ignored = [];

    /** @var list<array{string, list<string>}> each rule and its patterns */
    private array $rules = [];

    public function __construct(TestCall $test)
    {
        $rule       = $this;
        $test->body = static fn (): null => $rule->judge();
    }

    /** @param string|list<string> ...$targets */
    public function expect(string|array ...$targets): self
    {
        $this->targets = [...$this->targets, ...self::flat($targets)];

        return $this;
    }

    /** @param string|list<string> ...$patterns */
    public function ignoring(string|array ...$patterns): self
    {
        $this->ignored = [...$this->ignored, ...self::flat($patterns)];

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
                throw new Error("crucible does not judge {$rule} yet.");
            }
        }

        $classes = Arch::classes();
        $targets = self::union($this->targets);
        $ignored = self::union($this->ignored);
        $targets = array_values(array_diff($targets, $ignored));
        if ($targets === []) {
            throw new AssertionFailed("Nothing in the source matches {$about}: a rule about no class enforces nothing.");
        }

        foreach ($this->rules as [$rule, $patterns]) {
            Assertions::$count++;
            [$expected, $broken] = $this->check($rule, $patterns, $classes, $targets);
            if ($broken !== []) {
                throw new AssertionFailed("Expected {$about} {$expected}.\n" . implode("\n", $broken));
            }
        }

        return null;
    }

    /**
     * @param array<string, array<string, mixed>> $classes
     * @param list<string> $targets
     * @param list<string> $patterns
     * @return array{string, list<string>}
     */
    private function check(string $rule, array $patterns, array $classes, array $targets): array
    {
        $own = array_keys($classes);
        $allowed = self::union($patterns);
        $names = static fn (array $keys): array => array_map(static fn (string $k): string => $classes[$k]['name'], $keys);
        return match ($rule) {
            'toOnlyBeUsedIn' => ['to be used only in ' . implode(', ', $patterns), self::usedOutside($classes, $targets, $allowed)],
            'toBeUsedInNothing' => ['to be used in nothing', self::usedOutside($classes, $targets, [])],
            'toUse' => ['to use ' . implode(', ', $patterns), array_values(array_filter($targets, function (string $key) use ($classes, $own, $patterns): bool {
                $refs = array_values(array_diff(array_intersect($classes[$key]['uses'], $own), [$key]));
                foreach ($refs as $ref) {
                    if (self::matches($classes[$ref]['name'], $patterns)) {
                        return false;
                    }
                }
                return true;
            }))],
            'toOnlyUse' => ['to use only ' . implode(', ', $patterns), self::onlyUse($classes, $own, $targets, $patterns)],
            'toUseNothing' => ['to use nothing from the source', self::onlyUse($classes, $own, $targets, [])],
            'toUseStrictTypes' => ['to use strict types', self::missing($classes, $targets, static fn (array $c): bool => !$c['strict'], 'does not declare strict types')],
            'toUseStrictEquality' => ['to use strict equality', self::missing($classes, $targets, static fn (array $c): bool => false, 'does not use strict equality')],
            'toBeFinal' => ['to be final', self::missing($classes, $targets, static fn (array $c): bool => !$c['final'], 'is not final')],
            'toBeReadonly' => ['to be readonly', self::missing($classes, $targets, static fn (array $c): bool => !$c['readonly'], 'is not readonly')],
            'toBeAbstract' => ['to be abstract', self::missing($classes, $targets, static fn (array $c): bool => !$c['abstract'] && $c['kind'] !== 'interface', 'is not abstract')],
            'toBeInterfaces' => ['to be interfaces', self::missing($classes, $targets, static fn (array $c): bool => $c['kind'] !== 'interface', 'is not an interface')],
            'toBeClasses' => ['to be classes', self::missing($classes, $targets, static fn (array $c): bool => $c['kind'] !== 'class', 'is not a class')],
            'toBeTraits' => ['to be traits', self::missing($classes, $targets, static fn (array $c): bool => $c['kind'] !== 'trait', 'is not a trait')],
            'toBeEnums' => ['to be enums', self::missing($classes, $targets, static fn (array $c): bool => $c['kind'] !== 'enum', 'is not an enum')],
            'toBeIntBackedEnums' => ['to be int-backed enums', self::missing($classes, $targets, static fn (array $c): bool => $c['kind'] !== 'enum' || $c['backing'] !== 'int', 'is not an int-backed enum')],
            'toBeStringBackedEnums' => ['to be string-backed enums', self::missing($classes, $targets, static fn (array $c): bool => $c['kind'] !== 'enum' || $c['backing'] !== 'string', 'is not a string-backed enum')],
            'toExtend' => ['to extend ' . implode(', ', $patterns), self::relation($classes, $targets, 'extends', $patterns, true)],
            'toImplement' => ['to implement ' . implode(', ', $patterns), self::relation($classes, $targets, 'implements', $patterns, true)],
            'toExtendNothing' => ['to extend nothing', self::missing($classes, $targets, static fn (array $c): bool => $c['extends'] !== [], 'extends another class')],
            'toImplementNothing' => ['to implement nothing', self::missing($classes, $targets, static fn (array $c): bool => $c['implements'] !== [], 'implements an interface')],
            'toUseTrait' => ['to use trait ' . implode(', ', $patterns), self::relation($classes, $targets, 'traits', $patterns, true)],
            'toHaveSuffix' => ['to have suffix ' . implode(', ', $patterns), self::missing($classes, $targets, static function (array $c) use ($patterns): bool {
                foreach ($patterns as $suffix) {
                    if (str_ends_with($c['name'], $suffix)) {
                        return false;
                    }
                }
                return true;
            }, 'does not have the suffix')],
            'toHaveMethodsDocumented' => ['to have documented methods', self::undocumented($classes, $targets, 'undocumented_methods', 'method is undocumented')],
            'toHavePropertiesDocumented' => ['to have documented properties', self::undocumented($classes, $targets, 'undocumented_properties', 'property is undocumented')],
            default => [$rule, []],
        };
    }

    /** @param array<string, array<string, mixed>> $classes @param list<string> $targets */
    private static function missing(array $classes, array $targets, callable $bad, string $why): array
    {
        $broken = [];
        foreach ($targets as $key) {
            if ($bad($classes[$key])) {
                $broken[] = "{$classes[$key]['name']} {$why}";
            }
        }
        return $broken;
    }

    /** @param array<string, array<string, mixed>> $classes @param list<string> $targets @param list<string> $patterns */
    private static function relation(array $classes, array $targets, string $field, array $patterns, bool $required): array
    {
        $broken = [];
        foreach ($targets as $key) {
            $found = false;
            foreach ($classes[$key][$field] as $related) {
                if (self::matches($related, $patterns)) {
                    $found = true;
                    break;
                }
            }
            if (!$found) {
                $broken[] = "{$classes[$key]['name']} has no matching {$field}";
            }
        }
        return $broken;
    }

    /** @param array<string, array<string, mixed>> $classes @param list<string> $targets */
    private static function undocumented(array $classes, array $targets, string $field, string $why): array
    {
        $broken = [];
        foreach ($targets as $key) {
            foreach ($classes[$key][$field] as $member) {
                $broken[] = "{$classes[$key]['name']}::{$member} {$why}";
            }
        }
        return $broken;
    }

    /** @param array<string, array<string, mixed>> $classes @param list<string> $own @param list<string> $targets @param list<string> $patterns */
    private static function onlyUse(array $classes, array $own, array $targets, array $patterns): array
    {
        $broken = [];
        foreach ($targets as $key) {
            foreach (array_intersect($classes[$key]['uses'], $own) as $used) {
                if ($used === $key) {
                    continue;
                }
                if ($patterns === [] || !self::matches($classes[$used]['name'], $patterns)) {
                    $broken[] = "{$classes[$key]['name']} uses {$classes[$used]['name']}";
                }
            }
        }
        return $broken;
    }

    /** @param list<string> $patterns */
    private static function matches(string $name, array $patterns): bool
    {
        foreach ($patterns as $pattern) {
            $keys = Arch::matching($pattern);
            if ($keys !== [] && in_array(strtolower($name), $keys, true)) {
                return true;
            }
            if (str_ends_with(strtolower($name), '\\' . strtolower(ltrim($pattern, '\\'))) || strtolower($name) === strtolower(ltrim($pattern, '\\'))) {
                return true;
            }
        }
        return false;
    }

    /**
     * Each class outside `$allowed` that uses one of `$targets`, other than itself.
     *
     * @param array<string, array<string, mixed>> $classes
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

    /** @param list<string> $patterns @return list<string> */
    private static function union(array $patterns): array
    {
        $keys = [];
        foreach ($patterns as $pattern) {
            $keys = [...$keys, ...Arch::matching($pattern)];
        }
        return array_values(array_unique($keys));
    }

    /** @param array<array-key, mixed> $arguments @return list<string> */
    private static function flat(array $arguments): array
    {
        $flat = [];
        array_walk_recursive($arguments, static function (mixed $value) use (&$flat): void {
            $flat[] = (string) $value;
        });
        return $flat;
    }
}
