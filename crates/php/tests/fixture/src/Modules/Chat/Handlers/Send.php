<?php

namespace Fixture\Modules\Chat\Handlers;

use Fixture\Modules\Wiki as Wiki;

// Reaches the Wiki module through an aliased namespace, the way a boundary is crossed unseen.
class Send
{
    public function page(): string
    {
        return Wiki\Page::class;
    }
}
