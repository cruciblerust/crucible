<?php

declare(strict_types=1);

namespace Crucible2\Runner\Double;

use ReflectionClass;
use ReflectionEnum;
use ReflectionIntersectionType;
use ReflectionMethod;
use ReflectionNamedType;
use ReflectionUnionType;
use Throwable;

/** One generated double's state: its configured methods and expectations. */
final class DoubleState
{
    /** @var array<string, list<MethodStub>> */
    private array $methods = [];

    /** @var list<MethodStub> */
    private array $all = [];

    public function __construct(public readonly object $object, public readonly string $type) {}

    public function stub(string $method, ?InvocationCount $count = null): MethodStub
    {
        $this->assertMethod($method);
        $stub = new MethodStub($this, $method);
        if ($count !== null) {
            $stub->expects($count);
        }
        $this->methods[$method][] = $stub;
        $this->all[] = $stub;

        return $stub;
    }

    /** @return list<MethodStub> */
    public function forMethod(string $method): array
    {
        return $this->methods[$method] ?? [];
    }

    public function expectationCount(): int
    {
        $count = 0;
        foreach ($this->all as $stub) {
            if ($stub->hasExpectation) {
                $count++;
            }
        }

        return $count;
    }

    private function assertMethod(string $method): void
    {
        if (method_exists($this->type, $method) || method_exists($this->object, $method)) {
            return;
        }
        if (method_exists($this->type, '__call') || method_exists($this->object, '__call')) {
            return;
        }
        $closest = null;
        $distance = PHP_INT_MAX;
        try {
            foreach ((new ReflectionClass($this->type))->getMethods() as $declared) {
                if ($declared->isStatic() || str_starts_with($declared->getName(), '__')) {
                    continue;
                }
                $d = levenshtein($method, $declared->getName());
                if ($d < $distance) {
                    $distance = $d;
                    $closest = $declared->getName();
                }
            }
        } catch (Throwable) {
        }
        $hint = $closest !== null && $distance <= max(2, intdiv(strlen($closest), 3))
            ? " Did you mean `{$closest}`?"
            : '';
        throw new \LogicException("Can't configure `{$method}` on a double for {$this->type} because it doesn't declare this method.{$hint}");
    }

    public function invoke(string $method, array $args): mixed
    {
        $candidates = $this->forMethod($method);
        $matching = array_values(array_filter($candidates, static fn (MethodStub $candidate): bool => $candidate->argsMatch($args)));
        // The most specific expectations win over generic ones, and among
        // equally specific ones the most recently declared wins (harvested
        // from jasonmccreary/double).
        $specific = array_values(array_filter($matching, static fn (MethodStub $candidate): bool => $candidate->isSpecific()));
        $pool = $specific !== [] ? $specific : $matching;
        $chosen = $pool === [] ? null : $pool[count($pool) - 1];
        if ($chosen !== null) {
            $chosen->calls[] = $args;
            $chosen->captureArguments($args);
            if ($chosen->hasReturn()) {
                return $chosen->nextReturn($args);
            }
        }

        return $this->defaultFor($method);
    }

    private function defaultFor(string $method): mixed
    {
        try {
            $reflection = new ReflectionMethod($this->type, $method);
        } catch (Throwable) {
            return null;
        }
        $type    = $reflection->getReturnType();
        $declaring = $reflection->getDeclaringClass()->getName();
        if ($type instanceof ReflectionUnionType) {
            foreach ($type->getTypes() as $member) {
                if ($member instanceof ReflectionNamedType && !$member->isBuiltin() && $member->getName() === 'null') {
                    return null;
                }
            }
            if ($type->allowsNull()) {
                return null;
            }
            $first = $type->getTypes()[0] ?? null;

            return $first instanceof ReflectionNamedType
                ? $this->resolveDefault($first, $declaring)
                : null;
        }
        if (!$type instanceof ReflectionNamedType) {
            return null;
        }
        if ($type->allowsNull()) {
            return null;
        }

        return $this->resolveDefault($type, $declaring);
    }

    private function resolveDefault(ReflectionNamedType $type, string $declaring): mixed
    {
        $name  = $type->getName();
        $lower = strtolower($name);
        if ($type->isBuiltin()) {
            return match ($lower) {
                'int'    => 0,
                'float'  => 0.0,
                'string' => '',
                'bool'   => false,
                'array', 'iterable' => [],
                default  => null,
            };
        }
        if (in_array($lower, ['self', 'static'], true) || ltrim($name, '\\') === ltrim($declaring, '\\')) {
            return $this->object;
        }
        if (enum_exists($name)) {
            $cases = (new ReflectionEnum($name))->getCases();

            return $cases === [] ? null : $cases[0]->getValue();
        }

        return null;
    }

    public function verify(): void
    {
        foreach ($this->all as $stub) {
            $stub->verify();
        }
    }
}
