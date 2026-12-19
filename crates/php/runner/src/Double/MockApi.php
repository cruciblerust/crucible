<?php

declare(strict_types=1);

namespace Crucible2\Runner\Double;

/** The methods every generated double carries. */
trait MockApi
{
    public function method(string $name): MethodStub
    {
        return Runtime::state($this)->stub($name, Runtime::takePending($this));
    }

    public function expects(InvocationCount $count): self
    {
        Runtime::pending($this, $count);

        return $this;
    }

    public function shouldReceive(string $name): MethodStub
    {
        return Runtime::state($this)->stub($name, Runtime::takePending($this));
    }
}
