    let links = chain.links();
    if links.is_empty() || links.len() > format.depth() {
        return None;
    }
@@@@
    let links = chain.links();
    if links.is_empty() || links.len() > format.depth() || l2 >= format.limit() {
        return None;
    }
