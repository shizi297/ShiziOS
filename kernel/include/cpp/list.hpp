/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include <list.h>

class ListHead : public list_head {
public:
    ListHead() {
        INIT_LIST_HEAD(this);
    }

    void add(ListHead *node) {
        list_add(node, this);
    }

    void add_tail(ListHead *node) {
        list_add_tail(node, this);
    }

    void del() {
        list_del(this);
    }

    void del_init() {
        list_del_init(this);
    }

    bool empty() const {
        return list_empty(this);
    }
};

class HlistNode : public hlist_node {
public:
    HlistNode() {
        INIT_HLIST_NODE(this);
    }

    void del() {
        hlist_del(this);
    }

    void del_init() {
        hlist_del_init(this);
    }
};