<?php

declare(strict_types=1);

namespace Crucible2\Runner\Double;

use ReflectionMethod;
use ReflectionNamedType;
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

    public function invoke(string $method, array $args): mixed
    {
        $candidates = $this->forMethod($method);
        $chosen = null;
        foreach ($candidates as $candidate) {
            if ($candidate->argsMatch($args)) {
                $chosen = $candidate;
                break;
            }
        }
        if ($chosen === null && $candidates !== []) {
            $chosen = $candidates[0];
        }
        if ($chosen !== null) {
            $chosen->calls[] = $args;
            $returns = $chosen->takeReturns();
            if ($returns !== []) {
                $action = $returns[0];
                return match ($action['kind']) {
                    'return'   => $action['value'],
                    'callback' => $action['value'](...$args),
                    'throw'    => throw $action['value'],
                    default    => null,
                };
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
        $type = $reflection->getReturnType();
        if (!$type instanceof ReflectionNamedType) {
            return null;
        }
        if ($type->allowsNull()) {
            return null;
        }
        return match ($type->getName()) {
            'void', 'never' => null,
            'self', 'static' => null,
            'int'    => 0,
            'float'  => 0.0,
            'string' => '',
            'bool'   => false,
            'array', 'iterable' => [],
            'mixed'  => null,
            default  => null,
        };
    }

    public function verify(): void
    {
        foreach ($this->all as $stub) {
            $stub->verify();
        }
    }
}
