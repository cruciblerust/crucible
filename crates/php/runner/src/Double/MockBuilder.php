<?php

declare(strict_types=1);

namespace Crucible2\Runner\Double;

/** getMockBuilder()/getStubBuilder()'s fluent builder. */
final class MockBuilder
{
    /** @var ?list<string> */
    private ?array $onlyMethods = null;

    public function __construct(private readonly Factory $factory, private readonly string $className) {}

    /** @param list<string> $methods */
    public function onlyMethods(array $methods): self
    {
        $this->onlyMethods = $methods;

        return $this;
    }

    /** @param list<string> $methods */
    public function setMethods(array $methods): self
    {
        return $this->onlyMethods($methods);
    }

    public function disableOriginalConstructor(): self
    {
        return $this;
    }

    public function disableOriginalClone(): self
    {
        return $this;
    }

    public function disableArgumentCloning(): self
    {
        return $this;
    }

    public function enableArgumentCloning(): self
    {
        return $this;
    }

    public function getMock(): object
    {
        return $this->factory->create($this->className, $this->onlyMethods);
    }

    public function getStub(): object
    {
        return $this->factory->create($this->className, $this->onlyMethods, true);
    }

    public function setStubClassName(string $className): self
    {
        return new self($this->factory, $className);
    }
}
