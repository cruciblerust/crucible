<?php

declare(strict_types=1);

namespace Crucible2\Runner\Double;

use ReflectionClass;
use ReflectionIntersectionType;
use ReflectionMethod;
use ReflectionNamedType;
use ReflectionParameter;
use ReflectionType;
use ReflectionUnionType;

/** Generates a class for a mock/stub from reflection, once per specification. */
final class Factory
{
    /** @var array<string, string> cache key => generated class name */
    private static array $generated = [];

    /** @var list<DoubleState> */
    public array $states = [];

    /**
     * @param class-string|list<class-string> $types
     * @param ?list<string> $onlyMethods
     */
    public function create(string|array $types, ?array $onlyMethods = null, bool $stub = false): object
    {
        $types = is_array($types) ? array_values($types) : [$types];
        foreach ($types as $type) {
            if (!class_exists($type) && !interface_exists($type)) {
                throw new DoubleCreationException("Cannot double unknown class or interface {$type}");
            }
        }
        $main = $types[0];
        $key = implode('&', $types) . '|' . ($onlyMethods === null ? '*' : implode(',', $onlyMethods));
        $class = self::$generated[$key] ??= $this->generate($key, $types, $onlyMethods);
        $object = (new ReflectionClass($class))->newInstanceWithoutConstructor();
        $state = new DoubleState($object, $main);
        Runtime::register($object, $state);
        if (!$stub && $onlyMethods === null) {
            // One empty test double is still usable without expectations.
        }
        $this->states[] = $state;

        return $object;
    }

    /**
     * @param list<class-string> $types
     * @param ?list<string> $onlyMethods
     */
    private function generate(string $key, array $types, ?array $onlyMethods): string
    {
        $main = $types[0];
        $reflection = new ReflectionClass($main);
        if ($reflection->isFinal() || $reflection->isEnum() || $reflection->isReadOnly()) {
            throw new DoubleCreationException("Cannot double final, readonly or enum type {$main}");
        }
        $class = 'CrucibleMock_' . md5($key);
        if (class_exists($class, false)) {
            return $class;
        }
        $parents = [];
        $interfaces = [];
        foreach ($types as $i => $type) {
            $r = new ReflectionClass($type);
            if ($r->isInterface()) {
                $interfaces[] = '\\' . $type;
            } elseif ($i === 0) {
                $parents[] = '\\' . $type;
            } else {
                $interfaces[] = '\\' . $type;
            }
        }
        $code = 'class ' . $class;
        if ($parents !== []) {
            $code .= ' extends ' . $parents[0];
        }
        $interfaces[] = '\\Crucible2\\Runner\\Double\\MockInterface';
        if ($interfaces !== []) {
            $code .= ' implements ' . implode(', ', $interfaces);
        }
        $code .= " {\n    use \\Crucible2\\Runner\\Double\\MockApi;\n";
        $seen = [];
        foreach ($types as $type) {
            $r = new ReflectionClass($type);
            foreach ($r->getMethods() as $method) {
                if ($method->isFinal() || $method->isPrivate() || $method->isStatic() || $method->isConstructor() || $method->isDestructor()) {
                    continue;
                }
                $name = $method->getName();
                if (isset($seen[$name])) {
                    continue;
                }
                if ($onlyMethods !== null && !in_array($name, $onlyMethods, true) && !$method->isAbstract()) {
                    continue;
                }
                if (in_array($name, ['method', 'expects', 'shouldReceive'], true)) {
                    continue;
                }
                $seen[$name] = true;
                $code .= $this->methodCode($method);
            }
        }
        $code .= "}\n";
        eval($code);

        return $class;
    }

    private function methodCode(ReflectionMethod $method): string
    {
        $params = [];
        foreach ($method->getParameters() as $param) {
            $params[] = $this->parameterCode($param);
        }
        $return = '';
        if ($method->hasReturnType()) {
            $return = ': ' . $this->typeCode($method->getReturnType()) . ' ';
        }
        $visibility = $method->isProtected() ? 'protected' : 'public';
        $name = $method->getName();
        $invoke = "\\Crucible2\\Runner\\Double\\Runtime::call(\$this, " . var_export($name, true) . ", func_get_args())";
        $body = $method->hasReturnType() && $this->typeCode($method->getReturnType()) === 'never'
            ? "throw new \\LogicException('unexpected call to never-returning mock method');"
            : (($method->hasReturnType() && $this->typeCode($method->getReturnType()) === 'void') ? "{$invoke};" : "return {$invoke};");
        return "    {$visibility} function {$name}(" . implode(', ', $params) . "){$return}{ {$body} }\n";
    }

    private function parameterCode(ReflectionParameter $param): string
    {
        $code = '';
        if ($param->hasType()) {
            $code .= $this->typeCode($param->getType()) . ' ';
        }
        if ($param->isPassedByReference()) {
            $code .= '&';
        }
        if ($param->isVariadic()) {
            $code .= '...';
        }
        $code .= '$' . $param->getName();
        if ($param->isDefaultValueAvailable()) {
            $code .= ' = ' . ($param->isDefaultValueConstant() ? $param->getDefaultValueConstantName() : var_export($param->getDefaultValue(), true));
        } elseif ($param->isOptional()) {
            $code .= ' = null';
        }

        return $code;
    }

    private function typeCode(ReflectionType $type): string
    {
        if ($type instanceof ReflectionNamedType) {
            $name = $type->getName();
            if (!$type->isBuiltin() && !in_array($name, ['self', 'static', 'parent'], true)) {
                $name = '\\' . $name;
            }
            return ($type->allowsNull() && $name !== 'mixed' && $name !== 'null' ? '?' : '') . $name;
        }
        if ($type instanceof ReflectionUnionType) {
            return implode('|', array_map(fn (ReflectionType $t): string => $this->typeCode($t), $type->getTypes()));
        }
        if ($type instanceof ReflectionIntersectionType) {
            return implode('&', array_map(fn (ReflectionType $t): string => $this->typeCode($t), $type->getTypes()));
        }

        return 'mixed';
    }

    public function expectationCount(): int
    {
        $count = 0;
        foreach ($this->states as $state) {
            $count += $state->expectationCount();
        }

        return $count;
    }

    public function verify(): void
    {
        foreach ($this->states as $state) {
            $state->verify();
        }
        $this->states = [];
    }
}
