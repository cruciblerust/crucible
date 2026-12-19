<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use Closure;
use ReflectionClass;
use ReflectionMethod;
use Throwable;

/** Additional Pest-style expectation matchers for the PHP side. */
trait MoreMatchers
{
    public function toBeBool(): self
    {
        return $this->holds(is_bool($this->value), 'to be a bool');
    }

    public function toBeCallable(): self
    {
        return $this->holds(is_callable($this->value), 'to be callable');
    }

    public function toBeIterable(): self
    {
        return $this->holds(is_iterable($this->value), 'to be iterable');
    }

    public function toBeScalar(): self
    {
        return $this->holds(is_scalar($this->value), 'to be scalar');
    }

    public function toBeResource(): self
    {
        return $this->holds(is_resource($this->value), 'to be a resource');
    }

    public function toBeTruthy(): self
    {
        return $this->holds((bool) $this->value, 'to be truthy');
    }

    public function toBeFalsy(): self
    {
        return $this->holds(!$this->value, 'to be falsy');
    }

    public function toBeList(): self
    {
        return $this->holds(is_array($this->value) && array_is_list($this->value), 'to be a list');
    }

    public function toBeInfinite(): self
    {
        return $this->holds(is_float($this->value) && is_infinite($this->value), 'to be infinite');
    }

    public function toBeNan(): self
    {
        return $this->holds(is_float($this->value) && is_nan($this->value), 'to be NaN');
    }

    public function toBeBetween(int|float $lower, int|float $upper): self
    {
        return $this->holds(is_numeric($this->value) && $this->value >= $lower && $this->value <= $upper, "to be between {$lower} and {$upper}");
    }

    public function toHaveLength(int $length): self
    {
        return $this->toHaveCount($length);
    }

    public function toHaveSameSize(iterable $other): self
    {
        $a = is_countable($this->value) ? count($this->value) : iterator_count($this->value);
        $b = is_countable($other) ? count($other) : iterator_count($other);
        return $this->holds($a === $b, "to have the same size as {$b} items");
    }

    public function toContainEqual(mixed $expected): self
    {
        $items = is_iterable($this->value) ? (is_array($this->value) ? $this->value : iterator_to_array($this->value)) : [];
        return $this->holds(in_array($expected, $items, false), 'to contain an equal ' . Export::value($expected));
    }

    public function toEqualCanonicalizing(mixed $expected): self
    {
        $sort = static function (mixed $v) use (&$sort): mixed {
            if (!is_array($v)) {
                return $v;
            }
            $v = array_map($sort, $v);
            sort($v);
            return $v;
        };
        return $this->holds($sort($this->value) == $sort($expected), 'to equal ' . Export::value($expected) . ' in any order');
    }

    public function toBeEqualCanonicalizing(mixed $expected): self
    {
        return $this->toEqualCanonicalizing($expected);
    }

    public function toBeEqualWithDelta(int|float $expected, float $delta): self
    {
        return $this->toEqualWithDelta($expected, $delta);
    }

    public function toEqualWithDelta(int|float $expected, float $delta): self
    {
        return $this->holds(is_numeric($this->value) && abs($this->value - $expected) <= $delta, "to be within {$delta} of {$expected}");
    }

    public function toMatchObject(object $expected): self
    {
        $actual = $this->value;
        if (!is_object($actual) || !$actual instanceof $expected) {
            return $this->holds(false, 'to match an object of ' . $expected::class);
        }
        foreach (get_object_vars($expected) as $key => $value) {
            if (!property_exists($actual, $key) || $actual->{$key} != $value) {
                return $this->holds(false, "to have {$key} equal to " . Export::value($value));
            }
        }
        return $this->holds(true, 'to match the object');
    }

    public function toHaveKeys(iterable $keys): self
    {
        $actual = is_array($this->value) ? $this->value : (is_iterable($this->value) ? iterator_to_array($this->value) : []);
        foreach ($keys as $key) {
            if (!array_key_exists($key, $actual)) {
                return $this->holds(false, 'to have the key ' . Export::value($key));
            }
        }
        return $this->holds(true, 'to have keys ' . Export::value(is_array($keys) ? $keys : iterator_to_array($keys)));
    }

    public function toHaveProperty(string $property, mixed ...$value): self
    {
        $has = is_array($this->value) ? array_key_exists($property, $this->value) : (is_object($this->value) && property_exists($this->value, $property));
        $this->holds($has, 'to have the property ' . Export::value($property));
        if ($value !== [] && !$this->negated && $has) {
            $actual = is_array($this->value) ? $this->value[$property] : $this->value->{$property};
            $this->holds($actual == $value[0], 'to have ' . Export::value($value[0]) . ' at ' . Export::value($property));
        }
        return $this->again();
    }

    public function toHaveAttribute(string $attribute, mixed ...$value): self
    {
        if (!is_object($this->value)) {
            return $this->holds(false, 'to have attribute ' . Export::value($attribute));
        }
        $found = false;
        foreach ((new ReflectionClass($this->value))->getAttributes() as $attr) {
            if ($attr->getName() === ltrim($attribute, '\\') || str_ends_with($attr->getName(), '\\' . ltrim($attribute, '\\'))) {
                $found = true;
                if ($value !== []) {
                    $found = $attr->getArguments() == $value[0] || $attr->getArguments() === $value[0];
                }
                break;
            }
        }
        return $this->holds($found, 'to have attribute ' . Export::value($attribute));
    }

    public function toHaveMethod(string $method): self
    {
        return $this->holds(is_object($this->value) && method_exists($this->value, $method), "to have the method {$method}");
    }

    public function toHaveMethods(array $methods): self
    {
        foreach ($methods as $method) {
            if (!is_object($this->value) || !method_exists($this->value, $method)) {
                return $this->holds(false, "to have the method {$method}");
            }
        }
        return $this->holds(true, 'to have methods ' . Export::value($methods));
    }

    public function toHaveConstructor(): self
    {
        return $this->holds(is_object($this->value) && (new ReflectionClass($this->value))->getConstructor() !== null, 'to have a constructor');
    }

    public function toHaveDestructor(): self
    {
        return $this->holds(is_object($this->value) && (new ReflectionClass($this->value))->getDestructor() !== null, 'to have a destructor');
    }

    public function toHaveProperties(array $properties): self
    {
        foreach ($properties as $property) {
            if (!is_object($this->value) || !property_exists($this->value, $property)) {
                return $this->holds(false, "to have the property {$property}");
            }
        }
        return $this->holds(true, 'to have properties ' . Export::value($properties));
    }

    public function toHaveMethodsDocumented(): self
    {
        if (!is_object($this->value)) {
            return $this->holds(false, 'to have documented methods');
        }
        foreach ((new ReflectionClass($this->value))->getMethods() as $method) {
            if ($method->getDeclaringClass()->getName() !== $this->value::class) {
                continue;
            }
            if (!str_contains((string) $method->getDocComment(), '/**')) {
                return $this->holds(false, "to have documented method {$method->getName()}");
            }
        }
        return $this->holds(true, 'to have documented methods');
    }

    public function toHavePropertiesDocumented(): self
    {
        if (!is_object($this->value)) {
            return $this->holds(false, 'to have documented properties');
        }
        foreach ((new ReflectionClass($this->value))->getProperties() as $property) {
            if ($property->getDeclaringClass()->getName() !== $this->value::class) {
                continue;
            }
            if (!str_contains((string) $property->getDocComment(), '/**')) {
                return $this->holds(false, "to have documented property {$property->getName()}");
            }
        }
        return $this->holds(true, 'to have documented properties');
    }

    public function toExtend(string $class): self
    {
        return $this->holds(is_string($this->value) && is_subclass_of($this->value, $class), "to extend {$class}");
    }

    public function toImplement(string $interface): self
    {
        return $this->holds(is_string($this->value) && is_subclass_of($this->value, $interface), "to implement {$interface}");
    }

    public function toUseTrait(string $trait): self
    {
        $traits = is_object($this->value) ? class_uses($this->value) : (is_string($this->value) ? class_uses($this->value) : []);
        return $this->holds(in_array($trait, $traits ?: [], true), "to use trait {$trait}");
    }

    public function toExtendNothing(): self
    {
        $parent = is_string($this->value) ? get_parent_class($this->value) : (is_object($this->value) ? get_parent_class($this->value) : false);
        return $this->holds($parent === false, 'to extend nothing');
    }

    public function toImplementNothing(): self
    {
        $interfaces = is_string($this->value) || is_object($this->value) ? class_implements($this->value) : [];
        return $this->holds($interfaces === [] || $interfaces === false, 'to implement nothing');
    }

    public function toBeFinal(): self
    {
        return $this->holds((is_object($this->value) || is_string($this->value)) && (new ReflectionClass($this->value))->isFinal(), 'to be final');
    }

    public function toBeAbstract(): self
    {
        return $this->holds((is_object($this->value) || is_string($this->value)) && (new ReflectionClass($this->value))->isAbstract(), 'to be abstract');
    }

    public function toBeReadonly(): self
    {
        return $this->holds((is_object($this->value) || is_string($this->value)) && (new ReflectionClass($this->value))->isReadOnly(), 'to be readonly');
    }

    public function toBeInterface(): self
    {
        return $this->holds(is_string($this->value) && interface_exists($this->value), 'to be an interface');
    }

    public function toBeClass(): self
    {
        return $this->holds(is_string($this->value) && class_exists($this->value) && !interface_exists($this->value) && !trait_exists($this->value) && !enum_exists($this->value), 'to be a class');
    }

    public function toBeTrait(): self
    {
        return $this->holds(is_string($this->value) && trait_exists($this->value), 'to be a trait');
    }

    public function toBeEnum(): self
    {
        return $this->holds(is_string($this->value) && enum_exists($this->value), 'to be an enum');
    }

    public function toBeIntBackedEnum(): self
    {
        return $this->holds(is_string($this->value) && enum_exists($this->value) && (new ReflectionClass($this->value))->isBacked() && (new ReflectionClass($this->value))->getBackingType()?->getName() === 'int', 'to be an int-backed enum');
    }

    public function toBeStringBackedEnum(): self
    {
        return $this->holds(is_string($this->value) && enum_exists($this->value) && (new ReflectionClass($this->value))->isBacked() && (new ReflectionClass($this->value))->getBackingType()?->getName() === 'string', 'to be a string-backed enum');
    }

    public function toBeInvokable(): self
    {
        return $this->holds(is_object($this->value) && method_exists($this->value, '__invoke'), 'to be invokable');
    }

    public function toBeClasses(): self
    {
        foreach ((array) $this->value as $v) {
            if (!is_string($v) || !class_exists($v)) {
                return $this->holds(false, 'to be classes');
            }
        }
        return $this->holds(true, 'to be classes');
    }

    public function toBeInterfaces(): self
    {
        foreach ((array) $this->value as $v) {
            if (!is_string($v) || !interface_exists($v)) {
                return $this->holds(false, 'to be interfaces');
            }
        }
        return $this->holds(true, 'to be interfaces');
    }

    public function toBeTraits(): self
    {
        foreach ((array) $this->value as $v) {
            if (!is_string($v) || !trait_exists($v)) {
                return $this->holds(false, 'to be traits');
            }
        }
        return $this->holds(true, 'to be traits');
    }

    public function toBeEnums(): self
    {
        foreach ((array) $this->value as $v) {
            if (!is_string($v) || !enum_exists($v)) {
                return $this->holds(false, 'to be enums');
            }
        }
        return $this->holds(true, 'to be enums');
    }

    public function toBeIntBackedEnums(): self
    {
        foreach ((array) $this->value as $v) {
            if (!is_string($v) || !enum_exists($v) || !(new ReflectionClass($v))->isBacked() || (new ReflectionClass($v))->getBackingType()?->getName() !== 'int') {
                return $this->holds(false, 'to be int-backed enums');
            }
        }
        return $this->holds(true, 'to be int-backed enums');
    }

    public function toBeStringBackedEnums(): self
    {
        foreach ((array) $this->value as $v) {
            if (!is_string($v) || !enum_exists($v) || !(new ReflectionClass($v))->isBacked() || (new ReflectionClass($v))->getBackingType()?->getName() !== 'string') {
                return $this->holds(false, 'to be string-backed enums');
            }
        }
        return $this->holds(true, 'to be string-backed enums');
    }

    public function toBeFile(): self
    {
        return $this->holds(is_string($this->value) && is_file($this->value), 'to be a file');
    }

    public function toBeReadableFile(): self
    {
        return $this->holds(is_string($this->value) && is_file($this->value) && is_readable($this->value), 'to be a readable file');
    }

    public function toBeWritableFile(): self
    {
        return $this->holds(is_string($this->value) && is_file($this->value) && is_writable($this->value), 'to be a writable file');
    }

    public function toBeReadableDirectory(): self
    {
        return $this->holds(is_string($this->value) && is_dir($this->value) && is_readable($this->value), 'to be a readable directory');
    }

    public function toBeWritableDirectory(): self
    {
        return $this->holds(is_string($this->value) && is_dir($this->value) && is_writable($this->value), 'to be a writable directory');
    }

    public function toBeAlpha(): self { return $this->holds(is_string($this->value) && ctype_alpha($this->value), 'to be alphabetic'); }
    public function toBeAlphaNumeric(): self { return $this->holds(is_string($this->value) && ctype_alnum($this->value), 'to be alphanumeric'); }
    public function toBeDigits(): self { return $this->holds(is_string($this->value) && ctype_digit($this->value), 'to be digits'); }
    public function toBeHexadecimal(): self { return $this->holds(is_string($this->value) && ctype_xdigit($this->value), 'to be hexadecimal'); }
    public function toBeLowercase(): self { return $this->holds(is_string($this->value) && mb_strtolower($this->value) === $this->value && mb_strtoupper($this->value) !== $this->value, 'to be lowercase'); }
    public function toBeUppercase(): self { return $this->holds(is_string($this->value) && mb_strtoupper($this->value) === $this->value && mb_strtolower($this->value) !== $this->value, 'to be uppercase'); }
    public function toBeCamelCase(): self { return $this->holds(is_string($this->value) && preg_match('/^[a-z][a-zA-Z0-9]*$/', $this->value) === 1, 'to be camelCase'); }
    public function toBeSnakeCase(): self { return $this->holds(is_string($this->value) && preg_match('/^[a-z][a-z0-9]*(?:_[a-z0-9]+)*$/', $this->value) === 1, 'to be snake_case'); }
    public function toBeKebabCase(): self { return $this->holds(is_string($this->value) && preg_match('/^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$/', $this->value) === 1, 'to be kebab-case'); }
    public function toBeStudlyCase(): self { return $this->holds(is_string($this->value) && preg_match('/^[A-Z][a-zA-Z0-9]*$/', $this->value) === 1, 'to be StudlyCase'); }
    public function toBeCasedCorrectly(): self { return $this->holds(is_string($this->value) && preg_match('/^[a-z][a-zA-Z0-9]*$/', $this->value) === 1, 'to be cased correctly'); }
    public function toBeSlug(): self { return $this->holds(is_string($this->value) && preg_match('/^[a-z0-9]+(?:-[a-z0-9]+)*$/', $this->value) === 1, 'to be a slug'); }
    public function toBeEmail(): self { return $this->holds(is_string($this->value) && filter_var($this->value, FILTER_VALIDATE_EMAIL) !== false, 'to be an email'); }
    public function toBeUrl(): self { return $this->holds(is_string($this->value) && filter_var($this->value, FILTER_VALIDATE_URL) !== false, 'to be a URL'); }
    public function toBeIpAddress(): self { return $this->holds(is_string($this->value) && filter_var($this->value, FILTER_VALIDATE_IP) !== false, 'to be an IP address'); }
    public function toBeMacAddress(): self { return $this->holds(is_string($this->value) && preg_match('/^([0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2}$/', $this->value) === 1, 'to be a MAC address'); }
    public function toBeDomain(): self { return $this->holds(is_string($this->value) && filter_var($this->value, FILTER_VALIDATE_DOMAIN, FILTER_FLAG_HOSTNAME) !== false, 'to be a domain'); }
    public function toBeUuid(): self { return $this->holds(is_string($this->value) && preg_match('/^[0-9a-f]{8}-[0-9a-f]{4}-[1-5][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i', $this->value) === 1, 'to be a UUID'); }
    public function toBeUlid(): self { return $this->holds(is_string($this->value) && preg_match('/^[0-9A-HJKMNP-TV-Z]{26}$/i', $this->value) === 1, 'to be a ULID'); }

    public function toMatchSnapshot(?string $name = null): self
    {
        Snapshot::match($this->value, $name);

        return $this->again();
    }

    public function toMatchInlineSnapshot(?string $expected = null): self
    {
        Snapshot::inline($this->value, $expected);

        return $this->again();
    }

    public function toContainOnlyInstancesOf(string $class): self
    {
        foreach (is_iterable($this->value) ? $this->value : [] as $item) {
            if (!$item instanceof $class) {
                return $this->holds(false, "to contain only instances of {$class}");
            }
        }
        return $this->holds(true, "to contain only instances of {$class}");
    }

    public function toHaveKeysed(string $key): self
    {
        return $this->toHaveKey($key);
    }

    /** Kaly-style harvesting: return the encapsulated value without asserting. */
    public function value(): mixed
    {
        return $this->value;
    }

    public function notToBe(mixed $expected): self { return $this->not->toBe($expected); }
    public function notToEqual(mixed $expected): self { return $this->not->toEqual($expected); }
    public function notToBeNull(): self { return $this->not->toBeNull(); }
    public function notToBeEmpty(): self { return $this->not->toBeEmpty(); }
    public function notToContain(mixed ...$needles): self { return $this->not->toContain(...$needles); }
    public function notToMatch(string $pattern): self { return $this->not->toMatch($pattern); }
    public function notToStartWith(string $prefix): self { return $this->not->toStartWith($prefix); }
    public function notToEndWith(string $suffix): self { return $this->not->toEndWith($suffix); }
    public function notToHaveCount(int $count): self { return $this->not->toHaveCount($count); }
    public function notToHaveKey(string|int $key): self { return $this->not->toHaveKey($key); }
}
